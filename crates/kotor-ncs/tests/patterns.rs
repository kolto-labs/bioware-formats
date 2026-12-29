//! Pattern tests for the decompiler pipeline.

mod common;

use common::{asm, AsmArg::*};
use kotor_ncs::{analyze, decompile, split, Game, Ncs, SplitError, SubKind};

fn asm_to_ncs(lines: &[(&str, Vec<common::AsmArg>)]) -> Ncs {
    let instructions = asm(lines);
    let declared_size = instructions
        .last()
        .map(|last| last.offset + 2)
        .unwrap_or(13);
    Ncs {
        declared_size,
        instructions,
    }
}

#[test]
fn golden_false_starting_conditional() {
    let ncs = asm_to_ncs(&[
        ("RSADDI", vec![]),
        ("JSR", vec![JumpAbs(23)]),
        ("RETN", vec![]),
        ("CONSTI", vec![Int(0)]),
        ("CPDOWNSP", vec![Int(-8), Int(4)]),
        ("MOVSP", vec![Int(-4)]),
        ("JMP", vec![JumpAbs(55)]),
        ("MOVSP", vec![Int(-4)]),
        ("RETN", vec![]),
    ]);
    let d = decompile(&ncs, Game::K1, &common::actions());
    assert_eq!(
        d.source.trim(),
        "int StartingConditional() {\n\treturn 0;\n}"
    );
}

#[test]
fn golden_k_pdan_juhani11_if() {
    let ncs = asm_to_ncs(&[
        ("JSR", vec![JumpAbs(21)]),
        ("RETN", vec![]),
        ("CONSTS", vec![Str("DAN_JEDI_PLOT".into())]),
        ("ACTION", vec![Int(580), Int(1)]),
        ("CONSTI", vec![Int(3)]),
        ("EQUALII", vec![]),
        ("JZ", vec![JumpAbs(91)]),
        ("CONSTI", vec![Int(4)]),
        ("CONSTS", vec![Str("DAN_JEDI_PLOT".into())]),
        ("ACTION", vec![Int(581), Int(2)]),
        ("JMP", vec![JumpAbs(91)]),
        ("CONSTI", vec![Int(2)]),
        ("CONSTS", vec![Str("DAN_JUHANI_PLOT".into())]),
        ("ACTION", vec![Int(581), Int(2)]),
        ("RETN", vec![]),
    ]);
    let d = decompile(&ncs, Game::K1, &common::actions());
    assert_eq!(
        d.source.trim(),
        "void main() {\n\tif (GetGlobalNumber(\"DAN_JEDI_PLOT\") == 3) {\n\t\tSetGlobalNumber(\"DAN_JEDI_PLOT\", 4);\n\t}\n\tSetGlobalNumber(\"DAN_JUHANI_PLOT\", 2);\n}"
    );
}

#[test]
fn golden_hjuh_h02_and_guard() {
    let ncs = asm_to_ncs(&[
        ("RSADDI", vec![]),
        ("JSR", vec![JumpAbs(23)]),
        ("RETN", vec![]),
        ("RSADDI", vec![]),
        ("CONSTS", vec![Str("G_JUHANIH_STATE".into())]),
        ("ACTION", vec![Int(580), Int(1)]),
        ("CONSTI", vec![Int(1)]),
        ("EQUALII", vec![]),
        ("CPTOPSP", vec![Int(-4), Int(4)]),
        ("JZ", vec![JumpAbs(100)]),
        ("ACTION", vec![Int(548), Int(0)]),
        ("ACTION", vec![Int(166), Int(1)]),
        ("CONSTS", vec![Str("T_LEVH".into())]),
        ("ACTION", vec![Int(580), Int(1)]),
        ("GTII", vec![]),
        ("LOGANDII", vec![]),
        ("CPDOWNSP", vec![Int(-8), Int(4)]),
        ("MOVSP", vec![Int(-4)]),
        ("CPTOPSP", vec![Int(-4), Int(4)]),
        ("JZ", vec![JumpAbs(202)]),
        ("CONSTI", vec![Int(2)]),
        ("CONSTS", vec![Str("G_JUHANIH_STATE".into())]),
        ("ACTION", vec![Int(581), Int(2)]),
        ("CONSTS", vec![Str("T_LEVH".into())]),
        ("ACTION", vec![Int(580), Int(1)]),
        ("CONSTI", vec![Int(1)]),
        ("ADDII", vec![]),
        ("CONSTS", vec![Str("T_LEVH".into())]),
        ("ACTION", vec![Int(581), Int(2)]),
        ("JMP", vec![JumpAbs(202)]),
        ("CPTOPSP", vec![Int(-4), Int(4)]),
        ("CPDOWNSP", vec![Int(-12), Int(4)]),
        ("MOVSP", vec![Int(-8)]),
        ("JMP", vec![JumpAbs(242)]),
        ("MOVSP", vec![Int(-4)]),
        ("MOVSP", vec![Int(-4)]),
        ("RETN", vec![]),
    ]);
    let d = decompile(&ncs, Game::K1, &common::actions());
    assert_eq!(
        d.source.trim(),
        "int StartingConditional() {\n\tint int1 = GetGlobalNumber(\"G_JUHANIH_STATE\") == 1 && GetHitDice(GetFirstPC()) > GetGlobalNumber(\"T_LEVH\");\n\tif (int1) {\n\t\tSetGlobalNumber(\"G_JUHANIH_STATE\", 2);\n\t\tSetGlobalNumber(\"T_LEVH\", GetGlobalNumber(\"T_LEVH\") + 1);\n\t}\n\treturn int1;\n}"
    );
}

#[test]
fn golden_while() {
    // Simpler 9b-only while: `int1 = 0; while (int1 < 3) { int1++; }`
    // L@43 CPTOPSP; JZ@59→91; body INCxSP postfix; JMP@85→43; X@91.
    let ncs = asm_to_ncs(&[
        ("JSR", vec![JumpAbs(21)]),
        ("RETN", vec![]),
        ("RSADDI", vec![]),
        ("CONSTI", vec![Int(0)]),
        ("CPDOWNSP", vec![Int(-8), Int(4)]),
        ("MOVSP", vec![Int(-4)]),
        ("CPTOPSP", vec![Int(-4), Int(4)]),
        ("CONSTI", vec![Int(3)]),
        ("LTII", vec![]),
        ("JZ", vec![JumpAbs(91)]),
        ("CPTOPSP", vec![Int(-4), Int(4)]),
        ("INCxSP", vec![Int(-8)]),
        ("MOVSP", vec![Int(-4)]),
        ("JMP", vec![JumpAbs(43)]),
        ("MOVSP", vec![Int(-4)]),
        ("RETN", vec![]),
    ]);
    let d = decompile(&ncs, Game::K1, &common::actions());
    assert_eq!(
        d.source.trim(),
        "void main() {\n\tint int1 = 0;\n\twhile (int1 < 3) {\n\t\tint1++;\n\t}\n}"
    );
}

#[test]
fn do_while_jz_skips_back_edge() {
    // §5.4: JZ immediately before the backward JMP, target == pos(JZ)+12.
    // L@43 body; JZ@79→91 (79+12); JMP@85→43.
    let ncs = asm_to_ncs(&[
        ("JSR", vec![JumpAbs(21)]),
        ("RETN", vec![]),
        ("RSADDI", vec![]),
        ("CONSTI", vec![Int(0)]),
        ("CPDOWNSP", vec![Int(-8), Int(4)]),
        ("MOVSP", vec![Int(-4)]),
        ("CPTOPSP", vec![Int(-4), Int(4)]),
        ("INCxSP", vec![Int(-8)]),
        ("MOVSP", vec![Int(-4)]),
        ("CPTOPSP", vec![Int(-4), Int(4)]),
        ("CONSTI", vec![Int(3)]),
        ("LTII", vec![]),
        ("JZ", vec![JumpAbs(91)]),
        ("JMP", vec![JumpAbs(43)]),
        ("MOVSP", vec![Int(-4)]),
        ("RETN", vec![]),
    ]);
    let d = decompile(&ncs, Game::K1, &common::actions());
    assert_eq!(
        d.source.trim(),
        "void main() {\n\tint int1 = 0;\n\tdo {\n\t\tint1++;\n\t} while (int1 < 3);\n}"
    );
}

#[test]
fn split_main_with_globals() {
    // (b) header JSR → globals; globals SAVEBP/JSR/RESTOREBP; then main; then sub1.
    // Offsets: globals@21, main@61, user1@69.
    let ins = asm(&[
        ("JSR", vec![JumpAbs(21)]),
        ("RETN", vec![]),
        ("RSADDI", vec![]),
        ("CONSTI", vec![Int(0)]),
        ("CPDOWNSP", vec![Int(-8), Int(4)]),
        ("MOVSP", vec![Int(-4)]),
        ("SAVEBP", vec![]),
        ("JSR", vec![JumpAbs(61)]),
        ("RESTOREBP", vec![]),
        ("MOVSP", vec![Int(-4)]),
        ("RETN", vec![]),
        ("CONSTI", vec![Int(0)]),
        ("RETN", vec![]),
        ("RETN", vec![]),
    ]);
    let p = split(&ins).unwrap();
    assert!(!p.conditional_header);
    let g = p.globals.expect("globals sub");
    assert_eq!(g.kind, SubKind::Globals);
    assert_eq!(g.start_pos, 21);
    assert_eq!(p.main.kind, SubKind::Main);
    assert_eq!(p.main.start_pos, 61);
    assert_eq!(p.users.len(), 1);
    assert_eq!(p.users[0].kind, SubKind::User(1));
    assert_eq!(p.users[0].start_pos, 69);
}

#[test]
fn split_savebp_alone_is_main_not_globals() {
    // Globals only when the first sub has SAVEBP/RESTOREBP *and* another sub follows.
    let ins = asm(&[
        ("JSR", vec![JumpAbs(21)]),
        ("RETN", vec![]),
        ("RSADDI", vec![]),
        ("SAVEBP", vec![]),
        ("RESTOREBP", vec![]),
        ("RETN", vec![]),
    ]);
    let p = split(&ins).unwrap();
    assert!(p.globals.is_none());
    assert_eq!(p.main.start_pos, 21);
    assert!(p.users.is_empty());
}

#[test]
fn split_jsr_target_must_be_a_sub_start() {
    let ins = asm(&[
        ("JSR", vec![JumpAbs(99)]),
        ("RETN", vec![]),
        ("CONSTI", vec![Int(0)]),
        ("RETN", vec![]),
    ]);
    match split(&ins) {
        Err(SplitError::JsrTargetNotSub { target: 99, .. }) => {}
        other => panic!("expected JsrTargetNotSub, got {other:?}"),
    }
}

#[test]
fn cfg_starting_conditional_dead_epilogue() {
    let ins = asm(&[
        ("RSADDI", vec![]),
        ("JSR", vec![JumpAbs(23)]),
        ("RETN", vec![]),
        ("CONSTI", vec![Int(0)]),
        ("CPDOWNSP", vec![Int(-8), Int(4)]),
        ("MOVSP", vec![Int(-4)]),
        ("JMP", vec![JumpAbs(55)]),
        ("MOVSP", vec![Int(-4)]),
        ("RETN", vec![]),
    ]);
    let p = split(&ins).unwrap();
    let cfg = analyze(&ins, &p.main, &[]);
    let dead_movsp = ins.iter().position(|i| i.offset == 49).unwrap();
    assert!(cfg.dead[dead_movsp]);
}

#[test]
fn golden_pman_comp08_full() {
    // §9.4 (4) k_pman_comp08: while + AssignCommand STORE_STATE + i++.
    // Offsets match the research dump (CONSTS "man28_turret02" is 14 bytes).
    let ncs = asm_to_ncs(&[
        ("JSR", vec![JumpAbs(21)]),
        ("RETN", vec![]),
        ("RSADDI", vec![]),
        ("CONSTI", vec![Int(1)]),
        ("CPDOWNSP", vec![Int(-8), Int(4)]),
        ("MOVSP", vec![Int(-4)]),
        ("RSADDO", vec![]),
        ("CPTOPSP", vec![Int(-8), Int(4)]),
        ("CONSTO", vec![Int(0)]),
        ("CONSTS", vec![Str("man28_turret02".into())]),
        ("ACTION", vec![Int(229), Int(3)]),
        ("CPDOWNSP", vec![Int(-8), Int(4)]),
        ("MOVSP", vec![Int(-4)]),
        ("CPTOPSP", vec![Int(-4), Int(4)]),
        ("ACTION", vec![Int(42), Int(1)]),
        ("JZ", vec![JumpAbs(258)]),
        ("CONSTI", vec![Int(1)]),
        ("CPTOPSP", vec![Int(-8), Int(4)]),
        ("ACTION", vec![Int(412), Int(2)]),
        ("STORE_STATE", vec![Int(0), Int(8)]),
        ("JMP", vec![JumpAbs(168)]),
        ("CONSTI", vec![Int(0)]),
        ("ACTION", vec![Int(548), Int(0)]),
        ("ACTION", vec![Int(37), Int(2)]),
        ("RETN", vec![]),
        ("CPTOPSP", vec![Int(-4), Int(4)]),
        ("ACTION", vec![Int(6), Int(2)]),
        ("CPTOPSP", vec![Int(-8), Int(4)]),
        ("INCxSP", vec![Int(-12)]),
        ("MOVSP", vec![Int(-4)]),
        ("CPTOPSP", vec![Int(-8), Int(4)]),
        ("CONSTO", vec![Int(0)]),
        ("CONSTS", vec![Str("man28_turret02".into())]),
        ("ACTION", vec![Int(229), Int(3)]),
        ("CPDOWNSP", vec![Int(-8), Int(4)]),
        ("MOVSP", vec![Int(-4)]),
        ("JMP", vec![JumpAbs(96)]),
        ("MOVSP", vec![Int(-8)]),
        ("RETN", vec![]),
    ]);
    let d = decompile(&ncs, Game::K1, &common::actions());
    assert_eq!(
        d.source.trim(),
        "\
void main() {
	int int1 = 1;
	object oNearestMan28_turret02 = GetNearestObjectByTag(\"man28_turret02\", OBJECT_SELF, int1);
	while (GetIsObjectValid(oNearestMan28_turret02)) {
		ChangeToStandardFaction(oNearestMan28_turret02, 1);
		AssignCommand(oNearestMan28_turret02, ActionAttack(GetFirstPC(), 0));
		int1++;
		oNearestMan28_turret02 = GetNearestObjectByTag(\"man28_turret02\", OBJECT_SELF, int1);
	}
}"
    );
}

#[test]
fn golden_pdan_mand04_or() {
    // §9.4 (5) k_pdan_mand04: || guard, GetGlobalNumber → nGlobal.
    let ncs = asm_to_ncs(&[
        ("RSADDI", vec![]),
        ("JSR", vec![JumpAbs(23)]),
        ("RETN", vec![]),
        ("RSADDI", vec![]),
        ("CONSTS", vec![Str("DAN_JON_STATE".into())]),
        ("ACTION", vec![Int(580), Int(1)]),
        ("CPDOWNSP", vec![Int(-8), Int(4)]),
        ("MOVSP", vec![Int(-4)]),
        ("CPTOPSP", vec![Int(-4), Int(4)]),
        ("CONSTI", vec![Int(0)]),
        ("EQUALII", vec![]),
        ("CPTOPSP", vec![Int(-4), Int(4)]),
        ("JZ", vec![JumpAbs(105)]),
        ("CPTOPSP", vec![Int(-4), Int(4)]),
        ("JZ", vec![JumpAbs(121)]),
        ("CPTOPSP", vec![Int(-8), Int(4)]),
        ("CONSTI", vec![Int(1)]),
        ("EQUALII", vec![]),
        ("LOGORII", vec![]),
        ("CPDOWNSP", vec![Int(-12), Int(4)]),
        ("MOVSP", vec![Int(-8)]),
        ("JMP", vec![JumpAbs(155)]),
        ("MOVSP", vec![Int(-4)]),
        ("MOVSP", vec![Int(-4)]),
        ("RETN", vec![]),
    ]);
    let d = decompile(&ncs, Game::K1, &common::actions());
    assert_eq!(
        d.source.trim(),
        "\
int StartingConditional() {
	int nGlobal = GetGlobalNumber(\"DAN_JON_STATE\");
	return nGlobal == 0 || nGlobal == 1;
}"
    );
}

#[test]
fn switch_with_default() {
    // §5.5: selector dup + JNZ cases + default + trailing MOVSP -4.
    // JNZ@67→79 (case 1), JMP@73→96 (default), JMP@90→107 (break/END).
    let ncs = asm_to_ncs(&[
        ("JSR", vec![JumpAbs(21)]),
        ("RETN", vec![]),
        ("RSADDI", vec![]),
        ("CONSTI", vec![Int(0)]),
        ("CPDOWNSP", vec![Int(-8), Int(4)]),
        ("MOVSP", vec![Int(-4)]),
        ("CPTOPSP", vec![Int(-4), Int(4)]),
        ("CPTOPSP", vec![Int(-4), Int(4)]),
        ("CONSTI", vec![Int(1)]),
        ("EQUALII", vec![]),
        ("JNZ", vec![JumpAbs(79)]),
        ("JMP", vec![JumpAbs(96)]),
        ("CONSTI", vec![Int(1)]),
        ("ACTION", vec![Int(4), Int(1)]),
        ("JMP", vec![JumpAbs(107)]),
        ("CONSTI", vec![Int(2)]),
        ("ACTION", vec![Int(4), Int(1)]),
        ("MOVSP", vec![Int(-4)]),
        ("MOVSP", vec![Int(-4)]),
        ("RETN", vec![]),
    ]);
    let d = decompile(&ncs, Game::K1, &common::actions());
    assert_eq!(
        d.source.trim(),
        "\
void main() {
	int int1 = 0;
	switch(int1) {
		case 1:
			PrintInteger(1);
			break;
		default:
			PrintInteger(2);
	}
}"
    );
}

#[test]
fn cfg_log_or_extra_jz_from_mand04_shape() {
    let ins = asm(&[
        ("JSR", vec![JumpAbs(21)]),
        ("RETN", vec![]),
        ("CONSTI", vec![Int(0)]),
        ("CPTOPSP", vec![Int(-4), Int(4)]),
        ("JZ", vec![JumpAbs(55)]),
        ("CPTOPSP", vec![Int(-4), Int(4)]),
        ("JZ", vec![JumpAbs(61)]),
        ("CONSTI", vec![Int(1)]),
        ("LOGORII", vec![]),
        ("RETN", vec![]),
    ]);
    let p = split(&ins).unwrap();
    let cfg = analyze(&ins, &p.main, &p.deferred);
    let extra_jz_idx = ins.iter().position(|i| i.offset == 49).unwrap();
    assert!(cfg.log_or_extra_jz.contains(&extra_jz_idx));
}

#[test]
fn early_return_in_void_if() {
    // Matches retail tr_doorguard2.ncs shape: `MOVSP -4; JMP -> RETN; JMP -> after_if;`
    // Offsets:
    //  13 JSR(6)->21, 19 RETN(2)
    //  21 RSADDI(2), 23 CONSTI(6), 29 CPDOWNSP(8), 37 MOVSP(6)
    //  43 CPTOPSP(8), 51 CONSTI(6), 57 EQUALII(2), 59 JZ(6)->83
    //  65 MOVSP(6), 71 JMP(6)->100, 77 JMP(6)->83
    //  83 CONSTI(6), 89 ACTION(5), 94 MOVSP(6), 100 RETN(2)
    let ncs = asm_to_ncs(&[
        ("JSR", vec![JumpAbs(21)]),
        ("RETN", vec![]),
        ("RSADDI", vec![]),
        ("CONSTI", vec![Int(0)]),
        ("CPDOWNSP", vec![Int(-8), Int(4)]),
        ("MOVSP", vec![Int(-4)]),
        ("CPTOPSP", vec![Int(-4), Int(4)]),
        ("CONSTI", vec![Int(1)]),
        ("EQUALII", vec![]),
        ("JZ", vec![JumpAbs(83)]),
        ("MOVSP", vec![Int(-4)]),
        ("JMP", vec![JumpAbs(100)]),
        ("JMP", vec![JumpAbs(83)]),
        ("CONSTI", vec![Int(2)]),
        ("ACTION", vec![Int(4), Int(1)]),
        ("MOVSP", vec![Int(-4)]),
        ("RETN", vec![]),
    ]);
    let d = decompile(&ncs, Game::K1, &common::actions());
    assert_eq!(
        d.source.trim(),
        "\
void main() {
	int int1 = 0;
	if (int1 == 1) {
		return;
	}
	PrintInteger(2);
}"
    );
}

#[test]
fn switch_with_break_and_early_return() {
    let mut ins = asm(&[
        ("JSR", vec![JumpAbs(0)]),
        ("RETN", vec![]),
        ("RSADDI", vec![]),
        ("CONSTI", vec![Int(0)]),
        ("CPDOWNSP", vec![Int(-8), Int(4)]),
        ("MOVSP", vec![Int(-4)]),
        ("CPTOPSP", vec![Int(-4), Int(4)]),
        // case 1 check
        ("CPTOPSP", vec![Int(-4), Int(4)]),
        ("CONSTI", vec![Int(1)]),
        ("EQUALII", vec![]),
        ("JNZ", vec![JumpAbs(0)]), // idx 10 -> case 1 (idx 16)
        // case 2 check
        ("CPTOPSP", vec![Int(-4), Int(4)]),
        ("CONSTI", vec![Int(2)]),
        ("EQUALII", vec![]),
        ("JNZ", vec![JumpAbs(0)]), // idx 14 -> case 2 (idx 19)
        ("JMP", vec![JumpAbs(0)]), // idx 15 -> switch_end (idx 21)
        // case 1 body: PrintInteger(1); break;
        ("CONSTI", vec![Int(1)]),
        ("ACTION", vec![Int(4), Int(1)]),
        ("JMP", vec![JumpAbs(0)]), // idx 18 -> switch_end (idx 21)
        // case 2 body: return;
        ("MOVSP", vec![Int(-8)]),
        ("JMP", vec![JumpAbs(0)]), // idx 20 -> RETN (idx 23)
        // switch_end
        ("MOVSP", vec![Int(-4)]),
        ("MOVSP", vec![Int(-4)]),
        ("RETN", vec![]),
    ]);
    let patch = |ins: &mut [kotor_ncs::Instruction], from: usize, to: usize| {
        let target = ins[to].offset;
        ins[from].args[0] = kotor_ncs::Arg::Jump(target);
    };
    patch(&mut ins, 0, 2);
    patch(&mut ins, 10, 16);
    patch(&mut ins, 14, 19);
    patch(&mut ins, 15, 21);
    patch(&mut ins, 18, 21);
    patch(&mut ins, 20, 23);
    let declared_size = ins.last().unwrap().offset + 2;
    let ncs = Ncs {
        declared_size,
        instructions: ins,
    };
    let d = decompile(&ncs, Game::K1, &common::actions());
    assert_eq!(
        d.source.trim(),
        "\
void main() {
	int int1 = 0;
	switch(int1) {
		case 1:
			PrintInteger(1);
			break;
		case 2:
			return;
	}
}"
    );
}

#[test]
fn early_return_in_void_if_else_and_trailing_jmp_cleaned() {
    let mut ins = asm(&[
        ("JSR", vec![JumpAbs(0)]),
        ("RETN", vec![]),
        ("RSADDI", vec![]),
        ("CONSTI", vec![Int(0)]),
        ("CPDOWNSP", vec![Int(-8), Int(4)]),
        ("MOVSP", vec![Int(-4)]),
        ("CPTOPSP", vec![Int(-4), Int(4)]),
        ("CONSTI", vec![Int(1)]),
        ("EQUALII", vec![]),
        ("JZ", vec![JumpAbs(0)]), // idx 9 -> else (idx 13)
        // then: return;
        ("MOVSP", vec![Int(-4)]),
        ("JMP", vec![JumpAbs(0)]), // idx 11 -> RETN (idx 17)
        ("JMP", vec![JumpAbs(0)]), // idx 12 -> after (idx 15)
        // else: PrintInteger(2);
        ("CONSTI", vec![Int(2)]),
        ("ACTION", vec![Int(4), Int(1)]),
        // after: trailing return; should be popped by cleanup
        ("MOVSP", vec![Int(-4)]),
        ("JMP", vec![JumpAbs(0)]), // idx 16 -> RETN (idx 17)
        ("RETN", vec![]),
    ]);
    let patch = |ins: &mut [kotor_ncs::Instruction], from: usize, to: usize| {
        let target = ins[to].offset;
        ins[from].args[0] = kotor_ncs::Arg::Jump(target);
    };
    patch(&mut ins, 0, 2);
    patch(&mut ins, 9, 13);
    patch(&mut ins, 11, 17);
    patch(&mut ins, 12, 15);
    patch(&mut ins, 16, 17);
    let declared_size = ins.last().unwrap().offset + 2;
    let ncs = Ncs {
        declared_size,
        instructions: ins,
    };
    let d = decompile(&ncs, Game::K1, &common::actions());
    assert_eq!(
        d.source.trim(),
        "\
void main() {
	int int1 = 0;
	if (int1 == 1) {
		return;
	} else {
		PrintInteger(2);
	}
}"
    );
}
