//! Code generator for the Chrome DevTools Protocol.
//!
//! Reads the JSON protocol description (as served by Chrome at `/json/protocol`)
//! and emits one Rust module per CDP domain with:
//!
//! * typed structs for every object type, command parameter set, command return
//!   value and event payload;
//! * string enums that round-trip unknown values (`Unrecognized(String)`), so a
//!   newer Chrome never breaks deserialization;
//! * `impl Command` / `impl Event` blocks carrying the wire method name, so the
//!   client can be generic over commands with zero string plumbing.
//!
//! Recursive types (e.g. `DOM.Node.contentDocument: DOM.Node`) are boxed only
//! where a cycle exists, keeping everything else allocation-free.

use serde::Deserialize;
use std::collections::{BTreeSet, HashMap, HashSet};
use std::fmt::Write;

// ---------------------------------------------------------------------------
// Protocol model
// ---------------------------------------------------------------------------

#[derive(Debug, Deserialize)]
pub struct Protocol {
    pub domains: Vec<Domain>,
}

#[derive(Debug, Deserialize)]
pub struct Domain {
    pub domain: String,
    #[serde(default)]
    pub description: Option<String>,
    #[serde(default)]
    pub dependencies: Vec<String>,
    #[serde(default)]
    pub types: Vec<TypeDef>,
    #[serde(default)]
    pub commands: Vec<CommandDef>,
    #[serde(default)]
    pub events: Vec<EventDef>,
    #[serde(default)]
    pub experimental: bool,
    #[serde(default)]
    pub deprecated: bool,
}

#[derive(Debug, Deserialize)]
pub struct TypeDef {
    pub id: String,
    #[serde(rename = "type")]
    pub kind: String,
    #[serde(default)]
    pub description: Option<String>,
    #[serde(default)]
    pub properties: Option<Vec<Prop>>,
    #[serde(default, rename = "enum")]
    pub enum_values: Option<Vec<String>>,
    #[serde(default)]
    pub items: Option<Box<Items>>,
    #[serde(default)]
    pub experimental: bool,
    #[serde(default)]
    pub deprecated: bool,
}

#[derive(Debug, Deserialize)]
pub struct Prop {
    pub name: String,
    #[serde(default)]
    pub description: Option<String>,
    #[serde(default, rename = "type")]
    pub kind: Option<String>,
    #[serde(default, rename = "$ref")]
    pub reference: Option<String>,
    #[serde(default)]
    pub optional: bool,
    #[serde(default)]
    pub items: Option<Box<Items>>,
    #[serde(default, rename = "enum")]
    pub enum_values: Option<Vec<String>>,
    #[serde(default)]
    pub experimental: bool,
    #[serde(default)]
    pub deprecated: bool,
}

#[derive(Debug, Deserialize)]
pub struct Items {
    #[serde(default, rename = "type")]
    pub kind: Option<String>,
    #[serde(default, rename = "$ref")]
    pub reference: Option<String>,
    #[serde(default)]
    pub items: Option<Box<Items>>,
}

#[derive(Debug, Deserialize)]
pub struct CommandDef {
    pub name: String,
    #[serde(default)]
    pub description: Option<String>,
    #[serde(default)]
    pub parameters: Vec<Prop>,
    #[serde(default)]
    pub returns: Vec<Prop>,
    #[serde(default)]
    pub experimental: bool,
    #[serde(default)]
    pub deprecated: bool,
}

#[derive(Debug, Deserialize)]
pub struct EventDef {
    pub name: String,
    #[serde(default)]
    pub description: Option<String>,
    #[serde(default)]
    pub parameters: Vec<Prop>,
    #[serde(default)]
    pub experimental: bool,
    #[serde(default)]
    pub deprecated: bool,
}

// ---------------------------------------------------------------------------
// Naming helpers
// ---------------------------------------------------------------------------

const RUST_KEYWORDS: &[&str] = &[
    "as", "break", "const", "continue", "else", "enum", "extern", "false", "fn", "for", "if",
    "impl", "in", "let", "loop", "match", "mod", "move", "mut", "pub", "ref", "return", "static",
    "struct", "trait", "true", "type", "unsafe", "use", "where", "while", "async", "await", "dyn",
    "abstract", "become", "box", "do", "final", "macro", "override", "priv", "typeof", "unsized",
    "virtual", "yield", "try", "gen",
];
/// Keywords that cannot be raw identifiers (`r#self` is invalid).
const NON_RAW_KEYWORDS: &[&str] = &["self", "Self", "super", "crate"];

/// `frameId` → `frame_id`, `documentURL` → `document_url`, `DOMSnapshot` → `dom_snapshot`.
pub fn snake_case(s: &str) -> String {
    let chars: Vec<char> = s.chars().collect();
    let mut out = String::with_capacity(s.len() + 4);
    for (i, &c) in chars.iter().enumerate() {
        if !c.is_ascii_alphanumeric() {
            if !out.is_empty() && !out.ends_with('_') {
                out.push('_');
            }
            continue;
        }
        if c.is_ascii_uppercase() {
            if i > 0 {
                let prev = chars[i - 1];
                let next_lower = chars.get(i + 1).is_some_and(|n| n.is_ascii_lowercase());
                let boundary = prev.is_ascii_lowercase()
                    || prev.is_ascii_digit()
                    || (prev.is_ascii_uppercase() && next_lower);
                if boundary && !out.is_empty() && !out.ends_with('_') {
                    out.push('_');
                }
            }
            out.push(c.to_ascii_lowercase());
        } else {
            out.push(c);
        }
    }
    while out.ends_with('_') {
        out.pop();
    }
    out
}

/// `mouseMoved` → `MouseMoved`, `a-rate` → `ARate`, `ctap2_0` → `Ctap20`, `1` → `V1`.
pub fn pascal_case(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut upper_next = true;
    for c in s.chars() {
        if !c.is_ascii_alphanumeric() {
            upper_next = true;
            continue;
        }
        if upper_next {
            out.push(c.to_ascii_uppercase());
            upper_next = false;
        } else {
            out.push(c);
        }
    }
    if out.is_empty() {
        return "Empty".to_string();
    }
    if out.starts_with(|c: char| c.is_ascii_digit()) {
        out.insert(0, 'V');
    }
    out
}

/// A safe Rust identifier for a struct field.
pub fn field_ident(name: &str) -> String {
    let mut s = snake_case(name);
    if s.is_empty() {
        s = "field".into();
    }
    if s.starts_with(|c: char| c.is_ascii_digit()) {
        s.insert(0, '_');
    }
    if NON_RAW_KEYWORDS.contains(&s.as_str()) {
        s.push('_');
    } else if RUST_KEYWORDS.contains(&s.as_str()) {
        s.insert_str(0, "r#");
    }
    s
}

fn upper_first(s: &str) -> String {
    let mut c = s.chars();
    match c.next() {
        Some(f) => f.to_ascii_uppercase().to_string() + c.as_str(),
        None => String::new(),
    }
}

/// Module name for a domain (`DOMSnapshot` → `dom_snapshot`).
pub fn module_name(domain: &str) -> String {
    let m = snake_case(domain);
    if RUST_KEYWORDS.contains(&m.as_str()) {
        format!("{m}_")
    } else {
        m
    }
}

// ---------------------------------------------------------------------------
// Generator
// ---------------------------------------------------------------------------

/// Which domains to emit.
pub enum Selection<'a> {
    All,
    /// These domains plus everything they transitively reference.
    Closure(&'a [&'a str]),
}

#[derive(Debug)]
pub struct GenError(pub String);
impl std::fmt::Display for GenError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}
impl std::error::Error for GenError {}

type Key = (String, String); // (domain, type id)

struct Ctx<'p> {
    types: HashMap<Key, &'p TypeDef>,
    /// For each object type, the set of object types reachable through direct
    /// (non-array) `$ref` fields. A field must be boxed when its target can
    /// reach the type that contains it.
    reach: HashMap<Key, HashSet<Key>>,
}

impl<'p> Ctx<'p> {
    fn resolve(&self, cur: &str, r: &str) -> Key {
        match r.split_once('.') {
            Some((d, t)) => (d.to_string(), t.to_string()),
            None => (cur.to_string(), r.to_string()),
        }
    }

    fn type_path(&self, cur: &str, r: &str) -> String {
        let (d, t) = self.resolve(cur, r);
        if d == cur {
            t
        } else {
            format!("super::{}::{}", module_name(&d), t)
        }
    }

    fn is_object(&self, k: &Key) -> bool {
        self.types
            .get(k)
            .is_some_and(|t| t.kind == "object" && t.properties.is_some())
    }

    fn needs_box(&self, owner: Option<&Key>, target: &Key) -> bool {
        let Some(owner) = owner else { return false };
        if !self.is_object(target) {
            return false;
        }
        target == owner || self.reach.get(target).is_some_and(|r| r.contains(owner))
    }
}

fn direct_object_refs(ctx_types: &HashMap<Key, &TypeDef>, dom: &str, t: &TypeDef) -> Vec<Key> {
    let mut v = Vec::new();
    for p in t.properties.iter().flatten() {
        if let Some(r) = &p.reference {
            let k = match r.split_once('.') {
                Some((d, n)) => (d.to_string(), n.to_string()),
                None => (dom.to_string(), r.clone()),
            };
            if ctx_types
                .get(&k)
                .is_some_and(|t| t.kind == "object" && t.properties.is_some())
            {
                v.push(k);
            }
        }
    }
    v
}

fn referenced_domains(d: &Domain) -> BTreeSet<String> {
    fn from_items(i: &Items, out: &mut BTreeSet<String>) {
        if let Some(r) = &i.reference {
            if let Some((dom, _)) = r.split_once('.') {
                out.insert(dom.to_string());
            }
        }
        if let Some(i) = &i.items {
            from_items(i, out);
        }
    }
    fn from_props(ps: &[Prop], out: &mut BTreeSet<String>) {
        for p in ps {
            if let Some(r) = &p.reference {
                if let Some((dom, _)) = r.split_once('.') {
                    out.insert(dom.to_string());
                }
            }
            if let Some(i) = &p.items {
                from_items(i, out);
            }
        }
    }
    let mut out: BTreeSet<String> = d.dependencies.iter().cloned().collect();
    for t in &d.types {
        from_props(t.properties.as_deref().unwrap_or(&[]), &mut out);
        if let Some(i) = &t.items {
            from_items(i, &mut out);
        }
    }
    for c in &d.commands {
        from_props(&c.parameters, &mut out);
        from_props(&c.returns, &mut out);
    }
    for e in &d.events {
        from_props(&e.parameters, &mut out);
    }
    out
}

/// Generate Rust source for the given protocol JSON.
pub fn generate(protocol_json: &str, selection: Selection<'_>) -> Result<String, GenError> {
    let proto: Protocol = serde_json::from_str(protocol_json)
        .map_err(|e| GenError(format!("invalid protocol json: {e}")))?;
    generate_from(&proto, selection)
}

pub fn generate_from(proto: &Protocol, selection: Selection<'_>) -> Result<String, GenError> {
    let by_name: HashMap<&str, &Domain> = proto
        .domains
        .iter()
        .map(|d| (d.domain.as_str(), d))
        .collect();

    // Resolve the domain set.
    let selected: BTreeSet<String> = match selection {
        Selection::All => by_name.keys().map(|s| s.to_string()).collect(),
        Selection::Closure(roots) => {
            let mut set = BTreeSet::new();
            let mut stack: Vec<String> = roots.iter().map(|s| s.to_string()).collect();
            while let Some(d) = stack.pop() {
                if !set.insert(d.clone()) {
                    continue;
                }
                let dom = by_name
                    .get(d.as_str())
                    .ok_or_else(|| GenError(format!("unknown domain `{d}`")))?;
                stack.extend(referenced_domains(dom));
            }
            set
        }
    };

    // Type index + reachability for cycle-aware boxing.
    let mut types: HashMap<Key, &TypeDef> = HashMap::new();
    for d in &proto.domains {
        for t in &d.types {
            types.insert((d.domain.clone(), t.id.clone()), t);
        }
    }
    let mut edges: HashMap<Key, Vec<Key>> = HashMap::new();
    for d in &proto.domains {
        for t in &d.types {
            edges.insert(
                (d.domain.clone(), t.id.clone()),
                direct_object_refs(&types, &d.domain, t),
            );
        }
    }
    let mut reach: HashMap<Key, HashSet<Key>> = HashMap::new();
    for k in edges.keys() {
        let mut seen = HashSet::new();
        let mut stack = edges[k].clone();
        while let Some(n) = stack.pop() {
            if seen.insert(n.clone()) {
                if let Some(next) = edges.get(&n) {
                    stack.extend(next.iter().cloned());
                }
            }
        }
        reach.insert(k.clone(), seen);
    }
    let ctx = Ctx { types, reach };

    let mut out = String::new();
    out.push_str("// @generated by sable-cdp-gen. Do not edit.\n\n");
    for d in proto
        .domains
        .iter()
        .filter(|d| selected.contains(&d.domain))
    {
        emit_domain(&mut out, &ctx, d)?;
    }
    Ok(out)
}

struct InlineEnum {
    name: String,
    values: Vec<String>,
    doc: Option<String>,
}

struct Emitter<'a, 'p> {
    ctx: &'a Ctx<'p>,
    domain: &'a str,
    names: HashSet<String>,
    inline_enums: Vec<InlineEnum>,
}

fn doc_attr(
    out: &mut String,
    indent: &str,
    desc: Option<&str>,
    experimental: bool,
    deprecated: bool,
) {
    let mut text = desc.unwrap_or("").trim().to_string();
    if experimental {
        text.push_str(if text.is_empty() {
            "**Experimental.**"
        } else {
            "\n\n**Experimental.**"
        });
    }
    if deprecated {
        text.push_str(if text.is_empty() {
            "**Deprecated.**"
        } else {
            "\n\n**Deprecated.**"
        });
    }
    if !text.is_empty() {
        let _ = writeln!(out, "{indent}#[doc = {:?}]", text);
    }
}

impl<'a, 'p> Emitter<'a, 'p> {
    fn claim(&mut self, name: String) -> String {
        if self.names.insert(name.clone()) {
            return name;
        }
        let alt = format!("{name}Enum");
        if self.names.insert(alt.clone()) {
            return alt;
        }
        for i in 2.. {
            let alt = format!("{name}{i}");
            if self.names.insert(alt.clone()) {
                return alt;
            }
        }
        unreachable!()
    }

    fn items_type(&self, i: &Items) -> String {
        if let Some(r) = &i.reference {
            return self.ctx.type_path(self.domain, r);
        }
        match i.kind.as_deref() {
            Some("array") => {
                let inner = i
                    .items
                    .as_deref()
                    .map(|x| self.items_type(x))
                    .unwrap_or_else(|| "::serde_json::Value".into());
                format!("::std::vec::Vec<{inner}>")
            }
            k => primitive(k),
        }
    }

    /// Rust type of a property (without `Option`).
    fn prop_type(&mut self, owner_name: &str, owner_key: Option<&Key>, p: &Prop) -> String {
        if let Some(r) = &p.reference {
            let path = self.ctx.type_path(self.domain, r);
            let target = self.ctx.resolve(self.domain, r);
            return if self.ctx.needs_box(owner_key, &target) {
                format!("::std::boxed::Box<{path}>")
            } else {
                path
            };
        }
        if let Some(values) = &p.enum_values {
            let name = self.claim(format!("{}{}", owner_name, pascal_case(&p.name)));
            self.inline_enums.push(InlineEnum {
                name: name.clone(),
                values: values.clone(),
                doc: p.description.clone(),
            });
            return name;
        }
        match p.kind.as_deref() {
            Some("array") => {
                let inner = p
                    .items
                    .as_deref()
                    .map(|x| self.items_type(x))
                    .unwrap_or_else(|| "::serde_json::Value".into());
                format!("::std::vec::Vec<{inner}>")
            }
            k => primitive(k),
        }
    }

    fn emit_struct(
        &mut self,
        out: &mut String,
        name: &str,
        owner_key: Option<&Key>,
        props: &[Prop],
        doc: (Option<&str>, bool, bool),
    ) -> Result<(), GenError> {
        struct Field {
            ident: String,
            wire: String,
            ty: String,
            optional: bool,
            doc: (Option<String>, bool, bool),
        }
        let mut fields = Vec::with_capacity(props.len());
        let mut idents = HashSet::new();
        for p in props {
            let ident = field_ident(&p.name);
            if !idents.insert(ident.clone()) {
                return Err(GenError(format!(
                    "{}.{name}: duplicate field ident `{ident}`",
                    self.domain
                )));
            }
            let ty = self.prop_type(name, owner_key, p);
            fields.push(Field {
                ident,
                wire: p.name.clone(),
                ty,
                optional: p.optional,
                doc: (p.description.clone(), p.experimental, p.deprecated),
            });
        }
        let all_optional = fields.iter().all(|f| f.optional);

        doc_attr(out, "    ", doc.0, doc.1, doc.2);
        if all_optional {
            out.push_str("    #[derive(Debug, Clone, PartialEq, Default, ::serde::Serialize, ::serde::Deserialize)]\n");
        } else {
            out.push_str("    #[derive(Debug, Clone, PartialEq, ::serde::Serialize, ::serde::Deserialize)]\n");
        }
        let _ = writeln!(out, "    pub struct {name} {{");
        for f in &fields {
            doc_attr(out, "        ", f.doc.0.as_deref(), f.doc.1, f.doc.2);
            if f.optional {
                let _ = writeln!(
                    out,
                    "        #[serde(rename = {:?}, default, skip_serializing_if = \"::std::option::Option::is_none\")]\n        pub {}: ::std::option::Option<{}>,",
                    f.wire, f.ident, f.ty
                );
            } else {
                let _ = writeln!(
                    out,
                    "        #[serde(rename = {:?})]\n        pub {}: {},",
                    f.wire, f.ident, f.ty
                );
            }
        }
        out.push_str("    }\n");

        if !all_optional {
            let required: Vec<&Field> = fields.iter().filter(|f| !f.optional).collect();
            let args = required
                .iter()
                .map(|f| format!("{}: {}", f.ident, f.ty))
                .collect::<Vec<_>>()
                .join(", ");
            let _ = writeln!(out, "    impl {name} {{");
            out.push_str("        /// Construct with all required fields; optional fields start as `None`.\n");
            let _ = writeln!(out, "        pub fn new({args}) -> Self {{");
            out.push_str("            Self {\n");
            for f in &fields {
                if f.optional {
                    let _ = writeln!(out, "                {}: None,", f.ident);
                } else {
                    let _ = writeln!(out, "                {},", f.ident);
                }
            }
            out.push_str("            }\n        }\n    }\n");
        }
        Ok(())
    }

    fn emit_enum(
        out: &mut String,
        name: &str,
        values: &[String],
        doc: Option<&str>,
        exp: bool,
        dep: bool,
    ) {
        let mut seen = HashSet::new();
        seen.insert("Unrecognized".to_string());
        let mut variants = Vec::with_capacity(values.len());
        for v in values {
            let mut base = pascal_case(v);
            if base == "Self" {
                base.push('_');
            }
            let mut ident = base.clone();
            let mut i = 2;
            while !seen.insert(ident.clone()) {
                ident = format!("{base}{i}");
                i += 1;
            }
            variants.push((ident, v.as_str()));
        }
        doc_attr(out, "    ", doc, exp, dep);
        out.push_str("    #[derive(Debug, Clone, PartialEq, Eq, Hash)]\n");
        let _ = writeln!(out, "    pub enum {name} {{");
        for (ident, wire) in &variants {
            let _ = writeln!(
                out,
                "        #[doc = {:?}]\n        {ident},",
                format!("`{wire}`")
            );
        }
        out.push_str("        /// A value this build of the protocol does not know about.\n");
        out.push_str("        Unrecognized(::std::string::String),\n    }\n");

        let _ = writeln!(out, "    impl {name} {{");
        out.push_str("        /// The wire representation.\n");
        out.push_str("        pub fn as_str(&self) -> &str {\n            match self {\n");
        for (ident, wire) in &variants {
            let _ = writeln!(out, "                Self::{ident} => {wire:?},");
        }
        out.push_str(
            "                Self::Unrecognized(s) => s.as_str(),\n            }\n        }\n",
        );
        out.push_str("        /// Parse from the wire representation (never fails).\n");
        out.push_str("        pub fn from_wire(s: ::std::string::String) -> Self {\n");
        out.push_str("            let known = match s.as_str() {\n");
        for (ident, wire) in &variants {
            let _ = writeln!(
                out,
                "                {wire:?} => ::std::option::Option::Some(Self::{ident}),"
            );
        }
        out.push_str("                _ => ::std::option::Option::None,\n            };\n");
        out.push_str("            match known {\n                ::std::option::Option::Some(v) => v,\n                ::std::option::Option::None => Self::Unrecognized(s),\n            }\n        }\n    }\n");
        let _ = writeln!(
            out,
            "    impl ::serde::Serialize for {name} {{\n        fn serialize<S: ::serde::Serializer>(&self, s: S) -> ::std::result::Result<S::Ok, S::Error> {{\n            s.serialize_str(self.as_str())\n        }}\n    }}"
        );
        let _ = writeln!(
            out,
            "    impl<'de> ::serde::Deserialize<'de> for {name} {{\n        fn deserialize<D: ::serde::Deserializer<'de>>(d: D) -> ::std::result::Result<Self, D::Error> {{\n            <::std::string::String as ::serde::Deserialize>::deserialize(d).map(Self::from_wire)\n        }}\n    }}"
        );
        let _ = writeln!(
            out,
            "    impl ::std::fmt::Display for {name} {{\n        fn fmt(&self, f: &mut ::std::fmt::Formatter<'_>) -> ::std::fmt::Result {{\n            f.write_str(self.as_str())\n        }}\n    }}"
        );
    }

    fn flush_inline_enums(&mut self, out: &mut String) {
        for e in std::mem::take(&mut self.inline_enums) {
            Self::emit_enum(out, &e.name, &e.values, e.doc.as_deref(), false, false);
        }
    }
}

fn primitive(kind: Option<&str>) -> String {
    match kind {
        Some("string") | Some("binary") => "::std::string::String",
        Some("integer") => "i64",
        Some("number") => "f64",
        Some("boolean") => "bool",
        _ => "::serde_json::Value", // any / object without properties
    }
    .to_string()
}

fn emit_domain(out: &mut String, ctx: &Ctx<'_>, d: &Domain) -> Result<(), GenError> {
    let mut e = Emitter {
        ctx,
        domain: &d.domain,
        names: HashSet::new(),
        inline_enums: Vec::new(),
    };
    // Reserve declared type names first so inline enums never shadow them.
    for t in &d.types {
        if !e.names.insert(t.id.clone()) {
            return Err(GenError(format!("duplicate type {}.{}", d.domain, t.id)));
        }
    }

    doc_attr(
        out,
        "",
        d.description.as_deref(),
        d.experimental,
        d.deprecated,
    );
    let _ = writeln!(out, "pub mod {} {{", module_name(&d.domain));
    out.push_str("    #[allow(unused_imports)]\n    use super::*;\n");
    let _ = writeln!(
        out,
        "    /// Wire name of this domain.\n    pub const DOMAIN: &str = {:?};\n",
        d.domain
    );

    // Types
    for t in &d.types {
        let key = (d.domain.clone(), t.id.clone());
        let doc = (t.description.as_deref(), t.experimental, t.deprecated);
        match (t.kind.as_str(), &t.enum_values, &t.properties) {
            ("string", Some(values), _) => {
                Emitter::emit_enum(out, &t.id, values, doc.0, doc.1, doc.2)
            }
            ("object", _, Some(props)) => e.emit_struct(out, &t.id, Some(&key), props, doc)?,
            ("array", _, _) => {
                let inner = t
                    .items
                    .as_deref()
                    .map(|i| e.items_type(i))
                    .unwrap_or_else(|| "::serde_json::Value".into());
                doc_attr(out, "    ", doc.0, doc.1, doc.2);
                let _ = writeln!(out, "    pub type {} = ::std::vec::Vec<{inner}>;", t.id);
            }
            (k, _, _) => {
                doc_attr(out, "    ", doc.0, doc.1, doc.2);
                let _ = writeln!(out, "    pub type {} = {};", t.id, primitive(Some(k)));
            }
        }
        e.flush_inline_enums(out);
    }

    // Commands
    for c in &d.commands {
        let base = upper_first(&c.name);
        let params = e.claim(format!("{base}Params"));
        let returns = e.claim(format!("{base}Returns"));
        let doc = (c.description.as_deref(), c.experimental, c.deprecated);
        e.emit_struct(out, &params, None, &c.parameters, doc)?;
        let rdoc = format!("Return value of [`{params}`].");
        e.emit_struct(out, &returns, None, &c.returns, (Some(&rdoc), false, false))?;
        let _ = writeln!(
            out,
            "    impl crate::protocol::Command for {params} {{\n        type Returns = {returns};\n        const METHOD: &'static str = \"{}.{}\";\n    }}",
            d.domain, c.name
        );
        e.flush_inline_enums(out);
    }

    // Events
    for ev in &d.events {
        let name = e.claim(format!("{}Event", upper_first(&ev.name)));
        let doc = (ev.description.as_deref(), ev.experimental, ev.deprecated);
        e.emit_struct(out, &name, None, &ev.parameters, doc)?;
        let _ = writeln!(
            out,
            "    impl crate::protocol::Event for {name} {{\n        const METHOD: &'static str = \"{}.{}\";\n    }}",
            d.domain, ev.name
        );
        e.flush_inline_enums(out);
    }

    out.push_str("}\n\n");
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn snake() {
        assert_eq!(snake_case("frameId"), "frame_id");
        assert_eq!(snake_case("documentURL"), "document_url");
        assert_eq!(snake_case("DOMSnapshot"), "dom_snapshot");
        assert_eq!(snake_case("backendDOMNodeId"), "backend_dom_node_id");
        assert_eq!(snake_case("AXNode"), "ax_node");
        assert_eq!(snake_case("outerHTML"), "outer_html");
        assert_eq!(snake_case("includeDOMRects"), "include_dom_rects");
        assert_eq!(snake_case("WebMCP"), "web_mcp");
        assert_eq!(snake_case("IO"), "io");
        assert_eq!(snake_case("x"), "x");
    }

    #[test]
    fn pascal() {
        assert_eq!(pascal_case("mouseMoved"), "MouseMoved");
        assert_eq!(pascal_case("a-rate"), "ARate");
        assert_eq!(
            pascal_case("RenderFrameHostReused_CrossSite"),
            "RenderFrameHostReusedCrossSite"
        );
        assert_eq!(pascal_case("1"), "V1");
        assert_eq!(pascal_case(""), "Empty");
    }

    #[test]
    fn idents() {
        assert_eq!(field_ident("type"), "r#type");
        assert_eq!(field_ident("override"), "r#override");
        assert_eq!(field_ident("self"), "self_");
        assert_eq!(field_ident("nodeId"), "node_id");
    }

    const MINI: &str = r#"{"domains":[
      {"domain":"A","types":[
        {"id":"Node","type":"object","properties":[
          {"name":"children","type":"array","items":{"$ref":"Node"},"optional":true},
          {"name":"contentDocument","$ref":"Node","optional":true},
          {"name":"other","$ref":"B.Leaf"},
          {"name":"kind","type":"string","enum":["cache-storage","cache_storage","1","self"]}
        ]},
        {"id":"Id","type":"integer"}
      ],"commands":[{"name":"getIt","parameters":[{"name":"id","$ref":"Id"}],"returns":[{"name":"node","$ref":"Node"}]}],
      "events":[{"name":"changed","parameters":[]}]},
      {"domain":"B","types":[{"id":"Leaf","type":"object","properties":[{"name":"x","type":"number"}]}]},
      {"domain":"C","types":[{"id":"Unused","type":"string"}]}
    ]}"#;

    #[test]
    fn generates_expected_shapes() {
        let code = generate(MINI, Selection::Closure(&["A"])).unwrap();
        // Self-reference is boxed, array self-reference is not, non-cyclic ref is not.
        assert!(
            code.contains("pub content_document: ::std::option::Option<::std::boxed::Box<Node>>")
        );
        assert!(code.contains("pub children: ::std::option::Option<::std::vec::Vec<Node>>"));
        assert!(code.contains("pub other: super::b::Leaf,"));
        // Colliding enum values are de-duplicated, digits are prefixed.
        assert!(
            code.contains("CacheStorage,")
                && code.contains("CacheStorage2,")
                && code.contains("V1,")
        );
        assert!(code.contains("Self_,"));
        // Command + event wiring.
        assert!(code.contains("const METHOD: &'static str = \"A.getIt\";"));
        assert!(code.contains("pub struct ChangedEvent {"));
        // Closure pulls in B but not C.
        assert!(code.contains("pub mod b {"));
        assert!(!code.contains("pub mod c {"));
    }
}
