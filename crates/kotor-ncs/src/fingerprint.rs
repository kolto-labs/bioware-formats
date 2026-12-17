//! Deterministic structural fingerprinting for compiled NCS subroutines and
//! global tables.
//!
//! Designed for cross-script matching and `#include` recovery:
//! - Intra-subroutine jumps (`JMP`, `JZ`, `JNZ`) are normalized to
//!   instruction-index deltas relative to the branch.
//! - Ordered call edges are resolved bottom-up over strongly connected
//!   components. Mutual recursion is independent of file order and entry.
//! - Relative global addresses are linked across callers and callees.
//!   Deferred bodies remain separate control-flow regions. A complete
//!   captured global frame may relocate, but the local frame cannot.
//! - Each subroutine receives both an `exact_hash` (preserving exact `BP`
//!   global offsets) and a `relocated_hash` (normalizing `BP` global offsets
//!   so functions from `#include` libraries match even when preceding includes
//!   shift their global frame offsets).
//!
//! Both hashes are candidate filters only. For example, decoded strings can
//! lose non-UTF-8 bytes, and distinct callees can share a fingerprint.
//! Verify a reconstruction by comparing the complete compiled file.

use std::collections::{BTreeSet, HashMap};

use crate::decode::{Arg, Instruction, Ncs};
use crate::globals::{simple_const_init, ty_from_rsadd};
use crate::split::{split, SubKind, SubRange};
use crate::{Const, Expr, NcsError, SubId, UnaryOp};

/// Initializer value observed for one global slot. An explicit negation
/// is included in the value. Consult the IR to distinguish instruction forms.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum GlobalInit {
    None,
    Int(i64),
    FloatBits(u32),
    Str(String),
    Object(i64),
    Complex,
}

/// Structural signature of one global variable slot in `#globals`.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct GlobalSlotSig {
    /// Reservation opcode mnemonic (e.g. `"RSADDI"`, `"RSADDF"`, `"RSADDS"`, `"RSADDO"`).
    pub rsadd_op: &'static str,
    pub init: GlobalInit,
}

/// Deterministic structural fingerprint of one compiled NCS subroutine.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SubFingerprint {
    pub id: SubId,
    pub start_pos: u32,
    pub end_pos: u32,
    pub ins_count: usize,
    /// Structural hash preserving exact BP (global) offsets.
    pub exact_hash: u128,
    /// Structural hash retaining relative BP distances across the call graph.
    /// A uniform frame shift does not change this hash.
    pub relocated_hash: u128,
    /// Sorted unique BP offsets referenced by this subroutine.
    pub bp_offsets: Vec<i64>,
    /// Sorted unique engine ACTION routine IDs called by this subroutine.
    pub actions: Vec<u16>,
}

/// Complete structural fingerprint of an NCS binary.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ProgramFingerprint {
    pub has_globals: bool,
    pub conditional_header: bool,
    pub globals: Vec<GlobalSlotSig>,
    pub globals_hash: u128,
    pub subs: Vec<SubFingerprint>,
    pub main: SubFingerprint,
}

/// Two FNV-style lanes with fixed seeds, for reproducible non-cryptographic indexing.
#[derive(Clone, Copy)]
struct Hasher128 {
    h1: u64,
    h2: u64,
}

impl Hasher128 {
    const FNV_OFFSET_1: u64 = 0xcbf2_9ce4_8422_2325;
    const FNV_PRIME_1: u64 = 0x0000_0100_0000_01b3;
    const FNV_OFFSET_2: u64 = 0x8422_2325_cbf2_9ce4;
    const FNV_PRIME_2: u64 = 0x0000_0100_0000_01b5;

    fn new() -> Self {
        Self {
            h1: Self::FNV_OFFSET_1,
            h2: Self::FNV_OFFSET_2,
        }
    }

    fn write_bytes(&mut self, bytes: &[u8]) {
        for &b in bytes {
            self.h1 ^= u64::from(b);
            self.h1 = self.h1.wrapping_mul(Self::FNV_PRIME_1);
            self.h2 ^= u64::from(b.wrapping_add(0x9e));
            self.h2 = self.h2.wrapping_mul(Self::FNV_PRIME_2);
        }
    }

    fn write_u8(&mut self, v: u8) {
        self.write_bytes(&[v]);
    }

    fn write_u32(&mut self, v: u32) {
        self.write_bytes(&v.to_le_bytes());
    }

    fn write_i64(&mut self, v: i64) {
        self.write_bytes(&v.to_le_bytes());
    }

    fn write_u128(&mut self, v: u128) {
        self.write_bytes(&v.to_le_bytes());
    }

    fn write_str(&mut self, s: &str) {
        self.write_u32(s.len() as u32);
        self.write_bytes(s.as_bytes());
    }

    fn finish(self) -> u128 {
        (u128::from(self.h1) << 64) | u128::from(self.h2)
    }
}

/// Reservations preceding SAVEBP in declaration order. An invalid range
/// yields no signatures. Complex initializers may also reserve temporaries,
/// so runs involving `Complex` are unsuitable for definitive matching.
pub fn extract_global_sigs(ins: &[Instruction], range: &SubRange) -> Vec<GlobalSlotSig> {
    let Some(slice) = ins.get(range.range.clone()) else {
        return Vec::new();
    };
    let mut slots = Vec::new();
    for (i, inst) in slice.iter().enumerate() {
        if matches!(inst.op, "SAVEBP" | "RESTOREBP" | "RETN") {
            break;
        }
        let Some(ty) = ty_from_rsadd(inst.op) else {
            continue;
        };
        let init = match simple_const_init(&slice[i..], ty) {
            Some(Expr::Const(Const::Int(v))) => GlobalInit::Int(i64::from(v)),
            Some(Expr::Const(Const::Float(v))) => GlobalInit::FloatBits(v.to_bits()),
            Some(Expr::Const(Const::Str(v))) => GlobalInit::Str(v),
            Some(Expr::Const(Const::Object(v))) => GlobalInit::Object(i64::from(v)),
            Some(Expr::Unary {
                op: UnaryOp::Neg,
                expr,
            }) => match *expr {
                Expr::Const(Const::Int(v)) => GlobalInit::Int(-i64::from(v)),
                Expr::Const(Const::Float(v)) => GlobalInit::FloatBits((-v).to_bits()),
                _ => GlobalInit::Complex,
            },
            _ => match slice.get(i + 1) {
                Some(next) if next.op == "SAVEBP" || ty_from_rsadd(next.op).is_some() => {
                    GlobalInit::None
                }
                _ => GlobalInit::Complex,
            },
        };
        slots.push(GlobalSlotSig {
            rsadd_op: inst.op,
            init,
        });
    }
    slots
}

/// Hash a slice of `GlobalSlotSig` deterministically.
pub fn hash_global_sigs(sigs: &[GlobalSlotSig]) -> u128 {
    let mut h = Hasher128::new();
    h.write_u32(sigs.len() as u32);
    for sig in sigs {
        h.write_str(sig.rsadd_op);
        match &sig.init {
            GlobalInit::None => h.write_u8(0),
            GlobalInit::Int(v) => {
                h.write_u8(1);
                h.write_i64(*v);
            }
            GlobalInit::FloatBits(bits) => {
                h.write_u8(2);
                h.write_u32(*bits);
            }
            GlobalInit::Str(s) => {
                h.write_u8(3);
                h.write_str(s);
            }
            GlobalInit::Object(v) => {
                h.write_u8(4);
                h.write_i64(*v);
            }
            GlobalInit::Complex => h.write_u8(5),
        }
    }
    h.finish()
}

fn is_bp_op(op: &str) -> bool {
    matches!(op, "CPTOPBP" | "CPDOWNBP" | "INCxBP" | "DECxBP")
}

fn error(msg: impl Into<String>) -> NcsError {
    NcsError {
        message: msg.into(),
    }
}

/// Compute fingerprints of decoded instructions, in file order. This
/// validates subroutine boundaries and branch targets, not the original
/// file's length, padding, or the VM's dynamic stack discipline.
pub fn fingerprint_ncs(ncs: &Ncs) -> Result<ProgramFingerprint, NcsError> {
    let ins = &ncs.instructions;
    let program = split(ins).map_err(|e| error(format!("split failed: {e:?}")))?;
    if program.users.len() > usize::from(u16::MAX) {
        return Err(error("too many subroutines for a 16-bit id"));
    }
    if !ins.windows(2).all(|pair| pair[0].offset < pair[1].offset) {
        return Err(error("instruction offsets must increase"));
    }
    let globals = program
        .globals
        .as_ref()
        .map(|g| extract_global_sigs(ins, g))
        .unwrap_or_default();
    let ranges: Vec<_> = std::iter::once(&program.main)
        .chain(&program.users)
        .collect();
    let by_start: HashMap<_, _> = ranges
        .iter()
        .enumerate()
        .map(|(i, r)| (r.start_pos, i))
        .collect();
    let mut edges = vec![Vec::new(); ranges.len()];
    let mut subs = Vec::with_capacity(ranges.len());
    for (i, range) in ranges.iter().enumerate() {
        for inst in &ins[range.range.clone()] {
            if inst.op == "JSR" {
                let [Arg::Jump(target)] = inst.args.as_slice() else {
                    return Err(error(format!("invalid JSR at {}", inst.offset)));
                };
                let callee = by_start
                    .get(target)
                    .ok_or_else(|| error(format!("invalid JSR destination {target}")))?;
                edges[i].push(*callee);
            }
        }
        subs.push(compute_sub(ins, range, globals.len())?);
    }
    link_calls(&mut subs, &edges)?;
    Ok(ProgramFingerprint {
        has_globals: program.globals.is_some(),
        conditional_header: program.conditional_header,
        globals_hash: hash_global_sigs(&globals),
        globals,
        main: subs.remove(0),
        subs,
    })
}

/// Iterative Kosaraju. Start on the reversed graph to return callees first.
/// Never use native recursion, even for an untrusted, deeply nested call chain.
fn components(edges: &[Vec<usize>]) -> Vec<Vec<usize>> {
    let mut callers = vec![Vec::new(); edges.len()];
    for (i, callees) in edges.iter().enumerate() {
        for &j in callees {
            callers[j].push(i);
        }
    }
    let mut seen = vec![false; edges.len()];
    let mut order = Vec::new();
    for root in 0..edges.len() {
        if seen[root] {
            continue;
        }
        seen[root] = true;
        let mut stack = vec![(root, 0)];
        while let Some((i, next)) = stack.last_mut() {
            if let Some(&j) = callers[*i].get(*next) {
                *next += 1;
                if !seen[j] {
                    seen[j] = true;
                    stack.push((j, 0));
                }
            } else {
                order.push(*i);
                stack.pop();
            }
        }
    }
    seen.fill(false);
    let mut result = Vec::new();
    for root in order.into_iter().rev() {
        if seen[root] {
            continue;
        }
        let mut members = vec![root];
        seen[root] = true;
        let mut at = 0;
        while at < members.len() {
            for &j in &edges[members[at]] {
                if !seen[j] {
                    seen[j] = true;
                    members.push(j);
                }
            }
            at += 1;
        }
        result.push(members);
    }
    result
}

/// A call site's position is part of the local opcode stream. Append targets
/// in the same order. Retain aliases between BP accesses even when they occur
/// in separate functions, or when the caller only relays calls.
fn link_calls(subs: &mut [SubFingerprint], edges: &[Vec<usize>]) -> Result<(), NcsError> {
    let mut bases: Vec<_> = subs.iter().map(|s| s.bp_offsets.first().copied()).collect();
    for members in components(edges) {
        if members.len() == 1 && edges[members[0]].is_empty() {
            continue;
        }
        let local: HashMap<_, _> = members.iter().enumerate().map(|(i, &m)| (m, i)).collect();
        // Internal members still have local bases. External callees already
        // have the minimum over every global they can reach.
        let base = members
            .iter()
            .flat_map(|&m| std::iter::once(m).chain(edges[m].iter().copied()))
            .filter_map(|m| bases[m])
            .min();
        let mut internal = vec![Vec::new(); members.len()];
        let mut exact = Vec::new();
        let mut reloc = Vec::new();
        for (i, &m) in members.iter().enumerate() {
            let mut a = Hasher128::new();
            let mut b = Hasher128::new();
            a.write_u128(subs[m].exact_hash);
            b.write_u128(subs[m].relocated_hash);
            hash_distance(&mut b, bases[m], base);
            let mut names = HashMap::new();
            for &target in &edges[m] {
                // Distinguish two calls to one function from calls to two
                // distinct functions with identical instruction streams.
                let fresh = names.len() as u32;
                let ordinal = *names.entry(target).or_insert(fresh);
                a.write_u32(ordinal);
                b.write_u32(ordinal);
                if let Some(&peer) = local.get(&target) {
                    internal[i].push(peer);
                    a.write_u8(0xab);
                    b.write_u8(0xab);
                } else {
                    a.write_u8(0xaa);
                    b.write_u8(0xaa);
                    a.write_u128(subs[target].exact_hash);
                    b.write_u128(subs[target].relocated_hash);
                    hash_distance(&mut b, bases[target], base);
                }
            }
            exact.push(a.finish());
            reloc.push(b.finish());
        }
        let cyclic = members.len() > 1 || !internal[0].is_empty();
        if cyclic {
            exact = canonical_cycle(&exact, &internal)?;
            reloc = canonical_cycle(&reloc, &internal)?;
        }
        for (i, &m) in members.iter().enumerate() {
            subs[m].exact_hash = exact[i];
            subs[m].relocated_hash = reloc[i];
            bases[m] = base;
        }
    }
    Ok(())
}

fn hash_distance(h: &mut Hasher128, local: Option<i64>, base: Option<i64>) {
    if let (Some(v), Some(b)) = (local, base) {
        h.write_u8(1);
        h.write_i64(v - b);
    } else {
        h.write_u8(0);
    }
}

/// Canonicalize a strongly connected graph with ordered outgoing edges.
/// Starting at a vertex, BFS discovery ordinals label the entire graph
/// without file offsets. Try every occurrence of the rarest local label,
/// breaking frequency ties by label. Equal serializations are automorphisms:
/// a vertex uses the smallest ordinal in its orbit, never a file-order tie.
fn canonical_cycle(labels: &[u128], edges: &[Vec<usize>]) -> Result<Vec<u128>, NcsError> {
    let n = labels.len();
    let mut counts = HashMap::new();
    for &label in labels {
        *counts.entry(label).or_insert(0usize) += 1;
    }
    let (multiplicity, anchor) = counts
        .into_iter()
        .map(|(label, count)| (count, label))
        .min()
        .ok_or_else(|| error("empty recursive component"))?;
    // A homogeneous ring has just one orbit. Do not traverse it once per root.
    let ring = multiplicity == n
        && edges
            .iter()
            .all(|e| e.len() == edges[0].len() && e.iter().all(|&t| t == e[0]));
    let work = n.saturating_add(edges.iter().map(Vec::len).sum::<usize>());
    if !ring && work.saturating_mul(multiplicity) > 8_000_000 {
        return Err(error(format!(
            "recursive component of {n} functions exceeds canonical traversal budget"
        )));
    }
    let mut best = u128::MAX;
    let mut orbit = vec![usize::MAX; n];
    let mut order = Vec::with_capacity(n);
    let mut rank = vec![usize::MAX; n];
    for (root, &label) in labels.iter().enumerate() {
        if label != anchor {
            continue;
        }
        order.clear();
        order.push(root);
        rank.fill(usize::MAX);
        rank[root] = 0;
        let mut h = Hasher128::new();
        h.write_u32(n as u32);
        for i in 0..n {
            let cur = order[i];
            h.write_u128(labels[cur]);
            h.write_u32(edges[cur].len() as u32);
            for &target in &edges[cur] {
                if rank[target] == usize::MAX {
                    rank[target] = order.len();
                    order.push(target);
                }
                h.write_u32(rank[target] as u32);
            }
        }
        let key = h.finish();
        if key < best {
            best = key;
            orbit.copy_from_slice(&rank);
        } else if key == best {
            for (a, &b) in orbit.iter_mut().zip(&rank) {
                *a = (*a).min(b);
            }
        }
        if ring {
            orbit.fill(0);
            break;
        }
    }
    Ok(orbit
        .into_iter()
        .map(|id| {
            let mut h = Hasher128::new();
            h.write_u128(best);
            h.write_u32(id as u32);
            h.finish()
        })
        .collect())
}

/// Deferred code is executed from a VM state snapshot. A direct jump from
/// ordinary code into such a body (or out of one) is not a local branch.
fn deferred_owners(
    slice: &[Instruction],
    positions: &HashMap<u32, usize>,
) -> Result<Vec<usize>, NcsError> {
    if !slice.iter().any(|i| i.op == "STORE_STATE") {
        return Ok(Vec::new());
    }
    let mut owners = Vec::with_capacity(slice.len());
    let mut stack = Vec::new();
    for (i, inst) in slice.iter().enumerate() {
        if stack.last().is_some_and(|&(_, end)| end == i) {
            stack.pop();
        }
        owners.push(stack.last().map_or(0, |&(start, _)| start));
        if i > 0 && slice[i - 1].op == "STORE_STATE" {
            let bad = || error(format!("invalid deferred body at {}", inst.offset));
            let [Arg::Jump(target)] = inst.args.as_slice() else {
                return Err(bad());
            };
            let &end = positions.get(target).ok_or_else(bad)?;
            if end <= i + 1
                || slice[end - 1].op != "RETN"
                || stack.last().is_some_and(|&(_, parent)| end >= parent)
            {
                return Err(bad());
            }
            stack.push((i + 1, end));
        }
    }
    Ok(owners)
}

fn compute_sub(
    ins: &[Instruction],
    range: &SubRange,
    globals: usize,
) -> Result<SubFingerprint, NcsError> {
    let id = match range.kind {
        SubKind::Main => SubId::Main,
        SubKind::User(n) => SubId::User(n),
        SubKind::Globals => return Err(error("JSR to globals")),
    };
    let slice = &ins[range.range.clone()];
    let positions: HashMap<_, _> = slice
        .iter()
        .enumerate()
        .map(|(i, inst)| (inst.offset, i))
        .collect();
    let owners = deferred_owners(slice, &positions)?;
    let mut exact = Hasher128::new();
    let mut reloc = Hasher128::new();
    let mut bp_set = BTreeSet::new();
    let base = slice
        .iter()
        .filter(|i| is_bp_op(i.op))
        .filter_map(|i| match i.args.first() {
            Some(Arg::Int(v)) => i32::try_from(*v).ok(),
            _ => None,
        })
        .min()
        .map(i64::from)
        .unwrap_or(0);
    let mut actions = BTreeSet::new();
    for (idx, inst) in slice.iter().enumerate() {
        exact.write_str(inst.op);
        reloc.write_str(inst.op);
        let bad = || error(format!("invalid {} at {}", inst.op, inst.offset));
        let mut args = inst.args.as_slice();
        match inst.op {
            "ACTION" => {
                let (Some(routine), Some(argc)) = (inst.routine, inst.argc) else {
                    return Err(bad());
                };
                if args != [Arg::Int(routine.into()), Arg::Int(argc.into())] {
                    return Err(bad());
                }
                actions.insert(routine);
            }
            // Ordered targets are resolved in link_calls.
            "JSR" => continue,
            "STORE_STATE" => {
                let [Arg::Int(captured), Arg::Int(frame)] = args else {
                    return Err(bad());
                };
                if u32::try_from(*captured).is_err() || u32::try_from(*frame).is_err() {
                    return Err(bad());
                }
                exact.write_i64(*captured);
                // Only the entire globals snapshot is relocatable. Keep
                // partial captures distinct from one another and from full.
                reloc.write_i64(if *captured == globals as i64 * 4 {
                    -1
                } else {
                    *captured
                });
                exact.write_i64(*frame);
                reloc.write_i64(*frame);
                continue;
            }
            "JMP" | "JZ" | "JNZ" => {
                let [Arg::Jump(target)] = args else {
                    return Err(bad());
                };
                let dest = positions.get(target).ok_or_else(bad)?;
                if !owners.is_empty() && owners[*dest] != owners[idx] {
                    return Err(bad());
                }
                let delta = *dest as i64 - idx as i64;
                exact.write_i64(delta);
                reloc.write_i64(delta);
                continue;
            }
            op if is_bp_op(op) => {
                let [Arg::Int(bp), rest @ ..] = args else {
                    return Err(bad());
                };
                let valid = match op {
                    "INCxBP" | "DECxBP" => rest.is_empty(),
                    _ => matches!(rest, [Arg::Int(n)] if u16::try_from(*n).is_ok()),
                };
                if !valid || i32::try_from(*bp).is_err() {
                    return Err(bad());
                }
                bp_set.insert(*bp);
                exact.write_i64(*bp);
                reloc.write_i64(*bp - base);
                args = rest;
            }
            _ => {}
        }
        for arg in args {
            for h in [&mut exact, &mut reloc] {
                match arg {
                    Arg::Int(v) => {
                        h.write_u8(1);
                        h.write_i64(*v);
                    }
                    Arg::Float(v) => {
                        h.write_u8(2);
                        h.write_u32((*v as f32).to_bits());
                    }
                    Arg::Str(s) => {
                        h.write_u8(3);
                        h.write_str(s);
                    }
                    Arg::Jump(_) => return Err(bad()),
                }
            }
        }
    }
    Ok(SubFingerprint {
        id,
        start_pos: range.start_pos,
        end_pos: range.end_pos,
        ins_count: slice.len(),
        exact_hash: exact.finish(),
        relocated_hash: reloc.finish(),
        bp_offsets: bp_set.into_iter().collect(),
        actions: actions.into_iter().collect(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::decode::Instruction;

    fn inst(offset: u32, op: &'static str, args: Vec<Arg>) -> Instruction {
        Instruction {
            offset,
            op,
            args,
            routine: None,
            routine_name: None,
            argc: None,
        }
    }

    #[test]
    fn relocated_hash_is_invariant_to_bp_offset_shift() {
        // Two minimal NCS programs where sub1 reads a global at different BP offsets (-4 vs -12).
        let make_ncs = |bp_off: i64| Ncs {
            declared_size: 100,
            instructions: vec![
                inst(13, "JSR", vec![Arg::Jump(21)]),
                inst(19, "RETN", vec![]),
                // main at 21: calls user sub at 30
                inst(21, "JSR", vec![Arg::Jump(30)]),
                inst(27, "RETN", vec![]),
                // user sub at 30: CPTOPBP bp_off, 4 ; MOVSP -4 ; RETN
                inst(30, "CPTOPBP", vec![Arg::Int(bp_off), Arg::Int(4)]),
                inst(38, "MOVSP", vec![Arg::Int(-4)]),
                inst(44, "RETN", vec![]),
            ],
        };

        let fp1 = fingerprint_ncs(&make_ncs(-4)).unwrap();
        let fp2 = fingerprint_ncs(&make_ncs(-12)).unwrap();
        assert_eq!(fp1.subs.len(), 1);
        assert_eq!(fp2.subs.len(), 1);
        assert_ne!(fp1.subs[0].exact_hash, fp2.subs[0].exact_hash);
        assert_eq!(fp1.subs[0].relocated_hash, fp2.subs[0].relocated_hash);
    }

    #[test]
    fn relocation_preserves_distances_and_aliases() {
        let hash = |a, b| {
            let ncs = Ncs {
                declared_size: 35,
                instructions: vec![
                    inst(13, "JSR", vec![Arg::Jump(21)]),
                    inst(19, "RETN", vec![]),
                    inst(21, "INCxBP", vec![Arg::Int(a)]),
                    inst(27, "DECxBP", vec![Arg::Int(b)]),
                    inst(33, "RETN", vec![]),
                ],
            };
            fingerprint_ncs(&ncs).unwrap().main.relocated_hash
        };
        assert_eq!(hash(-8, -4), hash(-12, -8));
        assert_ne!(hash(-8, -4), hash(-12, -4));
        assert_ne!(hash(-8, -4), hash(-8, -8));
        assert_ne!(hash(-8, -4), hash(-4, -8));
    }

    #[test]
    fn reject_bad_targets_offsets_and_action_metadata() {
        let mut ncs = Ncs {
            declared_size: 29,
            instructions: vec![
                inst(13, "JSR", vec![Arg::Jump(21)]),
                inst(19, "RETN", vec![]),
                inst(21, "JZ", vec![Arg::Jump(22)]),
                inst(27, "RETN", vec![]),
            ],
        };
        assert!(fingerprint_ncs(&ncs).is_err());
        ncs.instructions[2].args = vec![Arg::Jump(27)];
        assert!(fingerprint_ncs(&ncs).is_ok());
        ncs.instructions[2] = inst(21, "ACTION", vec![Arg::Int(2), Arg::Int(1)]);
        assert!(fingerprint_ncs(&ncs).is_err());
        ncs.instructions[2].routine = Some(2);
        ncs.instructions[2].argc = Some(1);
        let fp = fingerprint_ncs(&ncs).unwrap();
        assert_eq!(fp.main.actions, [2]);
        ncs.instructions[3].offset = 21;
        assert!(fingerprint_ncs(&ncs).is_err());
    }

    #[test]
    fn deep_and_cyclic_calls_use_heap_and_propagate_callee_changes() {
        let mut instructions = Vec::new();
        for i in 0..4096 {
            let pos = 13 + i * 8;
            instructions.push(inst(pos, "JSR", vec![Arg::Jump(pos + 8)]));
            instructions.push(inst(pos + 6, "RETN", vec![]));
        }
        let last = 13 + 4096 * 8;
        instructions.push(inst(last, "JSR", vec![Arg::Jump(21)]));
        instructions.push(inst(last + 6, "RETN", vec![]));
        let mut ncs = Ncs {
            declared_size: last + 8,
            instructions,
        };
        let fp = fingerprint_ncs(&ncs).unwrap();
        assert_eq!(fp.subs.len(), 4095);
        assert_eq!(fp, fingerprint_ncs(&ncs).unwrap());
        ncs.instructions[8192].args = vec![Arg::Jump(last)];
        assert_ne!(
            fp.main.exact_hash,
            fingerprint_ncs(&ncs).unwrap().main.exact_hash
        );
    }

    /// Two recursive functions with distinct local bodies, encoded in either
    /// file order. Change the first JSR to enter their cycle on either side.
    fn mutual(reverse: bool, enter_b: bool, value_b: i64) -> ProgramFingerprint {
        let (a, b) = if reverse { (43, 29) } else { (29, 43) };
        let mut instructions = vec![
            inst(13, "JSR", vec![Arg::Jump(21)]),
            inst(19, "RETN", vec![]),
            inst(21, "JSR", vec![Arg::Jump(if enter_b { b } else { a })]),
            inst(27, "RETN", vec![]),
        ];
        for pos in [29, 43] {
            instructions.push(inst(
                pos,
                "CONSTI",
                vec![Arg::Int(if pos == a { 1 } else { value_b })],
            ));
            instructions.push(inst(
                pos + 6,
                "JSR",
                vec![Arg::Jump(if pos == a { b } else { a })],
            ));
            instructions.push(inst(pos + 12, "RETN", vec![]));
        }
        fingerprint_ncs(&Ncs {
            declared_size: 57,
            instructions,
        })
        .unwrap()
    }

    #[test]
    fn mutual_recursion_ignores_file_order_and_external_entry() {
        let original = mutual(false, false, 2);
        let reordered = mutual(true, false, 2);
        let other_entry = mutual(false, true, 2);
        assert_eq!(original.main.exact_hash, reordered.main.exact_hash);
        assert_ne!(original.main.exact_hash, other_entry.main.exact_hash);
        for (i, sub) in original.subs.iter().enumerate() {
            for equivalent in [&reordered.subs[1 - i], &other_entry.subs[i]] {
                assert_eq!(sub.exact_hash, equivalent.exact_hash);
                assert_eq!(sub.relocated_hash, equivalent.relocated_hash);
            }
            assert_ne!(sub.exact_hash, mutual(false, false, 3).subs[i].exact_hash);
        }
    }

    #[test]
    fn cyclic_orbits_and_ordered_edge_topology() {
        let graph = [vec![1, 2], vec![2, 3], vec![3, 0], vec![0, 1]];
        let paired = canonical_cycle(&[1, 2, 1, 2], &graph).unwrap();
        assert_eq!(paired[0], paired[2]);
        assert_eq!(paired[1], paired[3]);
        assert_ne!(paired[0], paired[1]);
        // Permute vertices 0 and 1 without changing call order.
        let shuffled = [vec![2, 3], vec![0, 2], vec![3, 1], vec![1, 0]];
        let reordered = canonical_cycle(&[2, 1, 1, 2], &shuffled).unwrap();
        assert_eq!(reordered, [paired[1], paired[0], paired[2], paired[3]]);
        // The first versus second edge now closes a different cycle.
        let changed = [vec![2, 1], vec![2, 3], vec![3, 0], vec![0, 1]];
        assert_ne!(paired, canonical_cycle(&[1, 2, 1, 2], &changed).unwrap());
    }

    #[test]
    fn decoded_bp_aliases_survive_across_calls() {
        let make = |a, b| {
            let ins = vec![
                inst(13, "JSR", vec![Arg::Jump(21)]),
                inst(19, "RETN", vec![]),
                inst(21, "INCxBP", vec![Arg::Int(a)]),
                inst(27, "JSR", vec![Arg::Jump(35)]),
                inst(33, "RETN", vec![]),
                inst(35, "DECxBP", vec![Arg::Int(b)]),
                inst(41, "RETN", vec![]),
            ];
            let bytes = crate::write(&Ncs {
                declared_size: 43,
                instructions: ins,
            })
            .unwrap();
            fingerprint_ncs(&crate::read(&bytes).unwrap()).unwrap()
        };
        let same = make(-4, -4);
        let shifted = make(-12, -12);
        let split = make(-12, -4);
        assert_eq!(same.main.bp_offsets, [-4]);
        assert_eq!(shifted.subs[0].bp_offsets, [-12]);
        assert_ne!(same.main.exact_hash, shifted.main.exact_hash);
        assert_eq!(same.main.relocated_hash, shifted.main.relocated_hash);
        assert_ne!(same.main.relocated_hash, split.main.relocated_hash);
        assert_eq!(
            make(-12, -4).main.relocated_hash,
            make(-16, -8).main.relocated_hash
        );
    }

    #[test]
    fn distinct_callees_with_identical_bodies_are_not_a_repeated_call() {
        let mut ncs = Ncs {
            declared_size: 39,
            instructions: vec![
                inst(13, "JSR", vec![Arg::Jump(21)]),
                inst(19, "RETN", vec![]),
                inst(21, "JSR", vec![Arg::Jump(35)]),
                inst(27, "JSR", vec![Arg::Jump(35)]),
                inst(33, "RETN", vec![]),
                inst(35, "RETN", vec![]),
                inst(37, "RETN", vec![]),
            ],
        };
        let repeated = fingerprint_ncs(&ncs).unwrap();
        ncs.instructions[3].args = vec![Arg::Jump(37)];
        let distinct = fingerprint_ncs(&ncs).unwrap();
        assert_eq!(repeated.subs, distinct.subs);
        assert_ne!(repeated.main.exact_hash, distinct.main.exact_hash);
        assert_ne!(repeated.main.relocated_hash, distinct.main.relocated_hash);
    }

    #[test]
    fn deferred_branches_cannot_escape_and_only_full_global_frames_relocate() {
        let mut ncs = Ncs {
            declared_size: 47,
            instructions: vec![
                inst(13, "JSR", vec![Arg::Jump(21)]),
                inst(19, "RETN", vec![]),
                inst(21, "STORE_STATE", vec![Arg::Int(0), Arg::Int(4)]),
                inst(31, "JMP", vec![Arg::Jump(45)]),
                inst(37, "JZ", vec![Arg::Jump(43)]),
                inst(43, "RETN", vec![]),
                inst(45, "RETN", vec![]),
            ],
        };
        let original = fingerprint_ncs(&ncs).unwrap().main;
        ncs.instructions[4].args[0] = Arg::Jump(45);
        assert!(fingerprint_ncs(&ncs).is_err());
        ncs.instructions[4].args[0] = Arg::Jump(43);
        ncs.instructions[2].args[0] = Arg::Int(4);
        let range = split(&ncs.instructions).unwrap().main;
        let shifted = compute_sub(&ncs.instructions, &range, 1).unwrap();
        assert_eq!(original.relocated_hash, shifted.relocated_hash);
        assert_ne!(original.exact_hash, shifted.exact_hash);
        let partial = compute_sub(&ncs.instructions, &range, 2).unwrap();
        assert_ne!(original.relocated_hash, partial.relocated_hash);
        ncs.instructions[2].args[1] = Arg::Int(8);
        let frame = compute_sub(&ncs.instructions, &range, 1).unwrap();
        assert_ne!(original.relocated_hash, frame.relocated_hash);
    }

    #[test]
    fn globals_require_valid_store_and_exclude_conditional_return() {
        let mut ins = vec![
            inst(0, "RSADDO", vec![]),
            inst(2, "RSADDI", vec![]),
            inst(4, "CONSTI", vec![Arg::Int(-1)]),
            inst(10, "CPDOWNSP", vec![Arg::Int(-8), Arg::Int(4)]),
            inst(18, "MOVSP", vec![Arg::Int(-4)]),
            inst(24, "SAVEBP", vec![]),
            inst(26, "RSADDI", vec![]),
            inst(28, "JSR", vec![Arg::Jump(36)]),
            inst(34, "RETN", vec![]),
        ];
        let mut range = SubRange {
            kind: SubKind::Globals,
            range: 0..ins.len(),
            start_pos: 0,
            end_pos: 34,
        };
        let sigs = extract_global_sigs(&ins, &range);
        assert_eq!(sigs.len(), 2);
        assert_eq!(sigs[0].init, GlobalInit::None);
        assert_eq!(sigs[1].init, GlobalInit::Int(-1));
        ins[3].args[0] = Arg::Int(-12);
        let changed = extract_global_sigs(&ins, &range);
        assert_eq!(changed[1].init, GlobalInit::Complex);
        assert_ne!(hash_global_sigs(&sigs), hash_global_sigs(&changed));
        range.range.end = usize::MAX;
        assert!(extract_global_sigs(&ins, &range).is_empty());
    }

    #[test]
    fn unary_global_literals_preserve_negation_and_negative_zero() {
        let mut ins = vec![
            inst(0, "RSADDI", vec![]),
            inst(2, "CONSTI", vec![Arg::Int(6)]),
            inst(8, "NEGI", vec![]),
            inst(10, "CPDOWNSP", vec![Arg::Int(-8), Arg::Int(4)]),
            inst(18, "MOVSP", vec![Arg::Int(-4)]),
            inst(24, "SAVEBP", vec![]),
        ];
        let range = SubRange {
            kind: SubKind::Globals,
            range: 0..ins.len(),
            start_pos: 0,
            end_pos: 24,
        };
        assert_eq!(
            extract_global_sigs(&ins, &range)[0].init,
            GlobalInit::Int(-6)
        );
        let globals = crate::build_globals(&ins, &range, crate::Game::K1).unwrap();
        assert!(matches!(
            globals.vars[0].init,
            Some(Expr::Unary {
                op: UnaryOp::Neg,
                ..
            })
        ));
        ins[1].args[0] = Arg::Int(i32::MIN.into());
        assert_eq!(
            extract_global_sigs(&ins, &range)[0].init,
            GlobalInit::Complex
        );
        ins[0].op = "RSADDF";
        ins[1] = inst(2, "CONSTF", vec![Arg::Float(0.0)]);
        assert_eq!(
            extract_global_sigs(&ins, &range)[0].init,
            GlobalInit::Complex
        );
        ins[2].op = "NEGF";
        assert_eq!(
            extract_global_sigs(&ins, &range)[0].init,
            GlobalInit::FloatBits((-0.0f32).to_bits())
        );
    }

    #[test]
    fn global_sigs_hash_is_deterministic() {
        let sigs = vec![
            GlobalSlotSig {
                rsadd_op: "RSADDI",
                init: GlobalInit::Int(42),
            },
            GlobalSlotSig {
                rsadd_op: "RSADDS",
                init: GlobalInit::Str("end_trask".into()),
            },
        ];
        let h1 = hash_global_sigs(&sigs);
        let h2 = hash_global_sigs(&sigs);
        assert_eq!(h1, h2);
        assert_ne!(h1, 0);
    }
}
