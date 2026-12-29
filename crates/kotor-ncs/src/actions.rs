use crate::ty::Ty;

/// One engine-function parameter.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ParamSig {
    pub ty: Ty,
    pub default: Option<String>,
}

/// One engine-function signature, indexed by its ACTION routine id.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ActionSig {
    pub name: String,
    pub ret: Ty,
    pub params: Vec<ParamSig>,
}

/// One file-scope constant declared in `nwscript.nss`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct NwConstant {
    pub ty: Ty,
    pub name: String,
    pub value: String,
}

/// Engine-function signatures supplied by the caller.
///
/// kotor-ncs ships no engine-function data. Build the table from the
/// `nwscript.nss` of the install being decompiled, or from your own list.
/// The position of a prototype is its ACTION routine id.
#[derive(Clone, Debug, Default)]
pub struct ActionTable {
    actions: Vec<Option<ActionSig>>,
    param_names: Vec<Vec<String>>,
    constants: Vec<NwConstant>,
}

impl ActionTable {
    /// A table with no functions. ACTION instructions fail to decompile.
    pub fn empty() -> Self {
        Self::default()
    }

    /// A table from signatures indexed by routine id; `None` marks a gap.
    pub fn new(actions: Vec<Option<ActionSig>>) -> Self {
        let param_names = Vec::new();
        Self {
            actions,
            param_names,
            constants: Vec::new(),
        }
    }

    /// Parse the function prototypes and constants of an `nwscript.nss` source.
    ///
    /// Comments are skipped. Prototypes are indexed in declaration order;
    /// file-scope constants are preserved for symbolic constant recovery.
    pub fn from_nwscript(src: &str) -> Self {
        let code = strip_comments(src);
        let mut actions = Vec::new();
        let mut param_names = Vec::new();
        let mut constants = Vec::new();
        for stmt in declarations(&code) {
            match parse_prototype_with_names(stmt) {
                ProtoParse::Parsed(sig, pnames) => {
                    actions.push(Some(sig));
                    param_names.push(pnames);
                }
                ProtoParse::Unparsed => {
                    actions.push(None);
                    param_names.push(Vec::new());
                }
                ProtoParse::NotProto => {
                    if let Some(c) = parse_constant(stmt) {
                        constants.push(c);
                    }
                }
            }
        }
        Self {
            actions,
            param_names,
            constants,
        }
    }

    /// Parameter names for an engine routine id, when parsed from `nwscript.nss`.
    pub fn param_names(&self, id: u16) -> Option<&[String]> {
        self.actions.get(id as usize)?.as_ref()?;
        self.param_names.get(id as usize).map(Vec::as_slice)
    }

    /// File-scope constants parsed from `nwscript.nss`.
    pub fn constants(&self) -> &[NwConstant] {
        &self.constants
    }

    /// Find a unique exact name. Ambiguous declarations have no unique id.
    pub fn find_by_name(&self, name: &str) -> Option<(u16, &ActionSig)> {
        let mut matching = self.actions.iter().enumerate().filter_map(|(i, slot)| {
            let sig = slot.as_ref()?;
            (sig.name == name).then_some((i, sig))
        });
        let (index, sig) = matching.next()?;
        matching
            .next()
            .is_none()
            .then_some((u16::try_from(index).ok()?, sig))
    }

    pub fn get(&self, id: u16) -> Option<&ActionSig> {
        self.actions.get(id as usize).and_then(|s| s.as_ref())
    }

    pub fn len(&self) -> usize {
        self.actions.len()
    }

    pub fn is_empty(&self) -> bool {
        self.actions.is_empty()
    }
}

fn strip_comments(src: &str) -> String {
    let b = src.as_bytes();
    let mut out = String::with_capacity(src.len());
    let (mut i, mut in_str) = (0, false);
    while i < b.len() {
        if in_str {
            let c = src[i..].chars().next().unwrap();
            out.push(c);
            if c == '"' {
                in_str = false;
            }
            i += c.len_utf8();
        } else if b[i] == b'"' {
            in_str = true;
            out.push('"');
            i += 1;
        } else if b[i] == b'#' || b[i..].starts_with(b"//") {
            while i < b.len() && !matches!(b[i], b'\n' | b'\r') {
                i += 1;
            }
        } else if b[i..].starts_with(b"/*") {
            i += 2;
            while i < b.len() && !b[i..].starts_with(b"*/") {
                i += 1;
            }
            i = (i + 2).min(b.len());
            out.push(' ');
        } else {
            let c = src[i..].chars().next().unwrap();
            out.push(c);
            i += c.len_utf8();
        }
    }
    out
}

// Only terminated declarations outside function and struct bodies.
// String literals may contain semicolons, braces or comment delimiters.
fn declarations(src: &str) -> Vec<&str> {
    let (mut depth, mut quoted, mut start) = (0usize, false, 0);
    let mut result = Vec::new();
    for (i, c) in src.char_indices() {
        match c {
            '"' => quoted = !quoted,
            '{' if !quoted => depth += 1,
            '}' if !quoted => {
                depth = depth.saturating_sub(1);
                start = i + 1;
            }
            ';' if !quoted && depth == 0 => {
                result.push(&src[start..i]);
                start = i + 1;
            }
            _ => {}
        }
    }
    result
}

fn identifier(s: &str) -> bool {
    matches!(s.as_bytes().first(), Some(b'a'..=b'z' | b'A'..=b'Z' | b'_'))
        && s.bytes().all(|c| c.is_ascii_alphanumeric() || c == b'_')
}

fn parse_ty(word: &str) -> Option<Ty> {
    Some(match word {
        "void" => Ty::Void,
        "int" | "INT" => Ty::Int,
        "float" => Ty::Float,
        "string" => Ty::Str,
        "object" | "OBJECT_ID" => Ty::Object,
        "effect" => Ty::Effect,
        "event" => Ty::Event,
        "location" => Ty::Location,
        "talent" => Ty::Talent,
        "vector" => Ty::Vector,
        "action" => Ty::Action,
        _ => return None,
    })
}

enum ProtoParse {
    Parsed(ActionSig, Vec<String>),
    /// Syntactically a prototype declaration, but uses an unrecognized type.
    /// Keep the slot as `None` so subsequent routine ids do not shift.
    Unparsed,
    NotProto,
}

fn parse_prototype_with_names(stmt: &str) -> ProtoParse {
    let stmt = stmt.trim();
    let Some(open) = stmt.find('(') else {
        return ProtoParse::NotProto;
    };
    let Some(rest) = stmt.get(open + 1..).and_then(|s| s.strip_suffix(')')) else {
        return ProtoParse::NotProto;
    };
    let mut head = stmt[..open].split_whitespace();
    let (Some(ret_word), Some(name), None) = (head.next(), head.next(), head.next()) else {
        return ProtoParse::NotProto;
    };
    if !identifier(ret_word) || !identifier(name) {
        return ProtoParse::NotProto;
    }
    let Some(raw_params) = split_params(rest) else {
        return ProtoParse::NotProto;
    };
    let mut parsed_params = Vec::new();
    for raw in raw_params {
        let raw = raw.trim();
        if raw.is_empty() {
            continue;
        }
        let (decl, default) = match raw.split_once('=') {
            Some((d, v)) => (d, Some(v.trim().to_string())),
            None => (raw, None),
        };
        let mut parts = decl.split_whitespace();
        let Some(ty_word) = parts.next() else {
            return ProtoParse::NotProto;
        };
        let pname = parts.next().unwrap_or("");
        if !identifier(ty_word)
            || (!pname.is_empty() && !identifier(pname))
            || parts.next().is_some()
        {
            return ProtoParse::NotProto;
        }
        parsed_params.push((ty_word, pname.to_string(), default));
    }
    let Some(ret) = parse_ty(ret_word) else {
        return ProtoParse::Unparsed;
    };
    let mut params = Vec::with_capacity(parsed_params.len());
    let mut pnames = Vec::with_capacity(parsed_params.len());
    for (ty_word, pname, default) in parsed_params {
        let Some(ty) = parse_ty(ty_word) else {
            return ProtoParse::Unparsed;
        };
        params.push(ParamSig { ty, default });
        pnames.push(pname);
    }
    ProtoParse::Parsed(
        ActionSig {
            name: name.to_string(),
            ret,
            params,
        },
        pnames,
    )
}

fn parse_constant(stmt: &str) -> Option<NwConstant> {
    let (lhs, rhs) = stmt.split_once('=')?;
    if rhs.trim().is_empty() {
        return None;
    }
    let mut words = lhs.split_whitespace();
    let first = words.next()?;
    let ty_word = if first == "const" {
        words.next()?
    } else {
        first
    };
    let ty = parse_ty(ty_word)?;
    let name = words.next()?;
    if words.next().is_some() || !identifier(name) || matches!(ty, Ty::Void | Ty::Action) {
        return None;
    }
    Some(NwConstant {
        ty,
        name: name.to_string(),
        value: rhs.trim().to_string(),
    })
}

/// Split on commas outside brackets and string literals.
fn split_params(s: &str) -> Option<Vec<&str>> {
    let (mut out, mut depth, mut in_str, mut start) = (Vec::new(), 0usize, false, 0);
    for (i, c) in s.char_indices() {
        match c {
            '"' => in_str = !in_str,
            '[' | '(' if !in_str => depth += 1,
            ']' | ')' if !in_str => depth = depth.checked_sub(1)?,
            ',' if !in_str && depth == 0 => {
                out.push(&s[start..i]);
                start = i + 1;
            }
            _ => {}
        }
    }
    out.push(&s[start..]);
    (depth == 0 && !in_str).then_some(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_and_values_preserve_routine_order() {
        let table = ActionTable::from_nwscript(
            r#"
            #define ENGINE_STRUCTURE_0 effect
            int TRUE = 1;
            void First(string sText = "a,;/*", vector v = [1, 2, 3]);
            const string TAG = "a; // (b)";
            void ignored() { int local = 2; }
            // int IgnoreMe();
            effect Second(object target);
        "#,
        );
        assert_eq!(table.len(), 2);
        assert_eq!(table.find_by_name("Second").unwrap().0, 1);
        assert_eq!(table.param_names(0).unwrap(), ["sText", "v"]);
        assert_eq!(
            table.get(0).unwrap().params[1].default.as_deref(),
            Some("[1, 2, 3]")
        );
        assert_eq!(table.constants().len(), 2);
        assert_eq!(table.constants()[0].name, "TRUE");
        assert_eq!(table.constants()[1].value, r#""a; // (b)""#);
    }

    #[test]
    fn malformed_and_ambiguous_declarations() {
        let table = ActionTable::from_nwscript("int Bad)(; int Broken(]); void F(); void F();");
        assert_eq!(table.len(), 2);
        assert!(table.find_by_name("F").is_none());
        assert!(ActionTable::new(vec![None]).param_names(0).is_none());
    }

    #[test]
    fn uppercase_type_aliases_and_unparsed_prototypes_preserve_routine_ids() {
        let table = ActionTable::from_nwscript(
            r#"
            void Before();
            void SetAvailableNPCId(INT nNPC, OBJECT_ID oidNPC);
            object GetPartyLeader();
            int RemoveNPCFromPartyToBase(int nNPC);
            void Future(CUSTOM_TY x);
            void After();
            CUSTOM_RET FutureRet();
            void End();
        "#,
        );
        assert_eq!(table.len(), 8);
        let sig = table.get(1).expect("SetAvailableNPCId");
        assert_eq!(sig.name, "SetAvailableNPCId");
        assert_eq!(sig.ret, Ty::Void);
        assert_eq!(
            sig.params.iter().map(|p| p.ty).collect::<Vec<_>>(),
            vec![Ty::Int, Ty::Object]
        );
        assert_eq!(table.param_names(1).unwrap(), ["nNPC", "oidNPC"]);
        assert_eq!(table.find_by_name("GetPartyLeader").unwrap().0, 2);
        assert_eq!(table.find_by_name("RemoveNPCFromPartyToBase").unwrap().0, 3);
        assert!(table.get(4).is_none());
        assert!(table.param_names(4).is_none());
        assert_eq!(table.find_by_name("After").unwrap().0, 5);
        assert!(table.get(6).is_none());
        assert!(table.param_names(6).is_none());
        assert_eq!(table.find_by_name("End").unwrap().0, 7);
    }
}
