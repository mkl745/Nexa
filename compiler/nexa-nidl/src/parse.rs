//! Recursive-descent NIDL parser.
//!
//! The parser is total over lexer output: every recovery path consumes a token,
//! reports a diagnostic, and continues at the next declaration boundary.

use crate::ast::*;
use crate::codes;
use crate::lexer::{Tok, Token, lex};

/// Parses a contract. Returns `None` when the source cannot be tokenized or the
/// header is missing.
pub fn parse(source: &str, path: &str, diagnostics: &mut Vec<Diagnostic>) -> Option<Contract> {
    let (tokens, docs) = match lex(source) {
        Ok(v) => v,
        Err(e) => {
            diagnostics.push(Diagnostic::new(
                codes::I0001,
                Severity::Error,
                e.message,
                path,
                e.line,
                e.column,
            ));
            return None;
        }
    };
    let mut p = Parser {
        tokens,
        position: 0,
        path,
        docs,
        diagnostics,
    };
    p.parse_contract()
}

struct Parser<'a> {
    tokens: Vec<Token>,
    position: usize,
    path: &'a str,
    docs: Vec<(u32, String)>,
    diagnostics: &'a mut Vec<Diagnostic>,
}

impl<'a> Parser<'a> {
    fn current(&self) -> &Token {
        &self.tokens[self.position.min(self.tokens.len() - 1)]
    }

    fn at(&self, kind: &Tok) -> bool {
        &self.current().kind == kind
    }

    fn at_ident(&self, name: &str) -> bool {
        matches!(&self.current().kind, Tok::Ident(s) if s == name)
    }

    fn bump(&mut self) -> Token {
        let t = self.current().clone();
        if self.position + 1 < self.tokens.len() {
            self.position += 1;
        }
        t
    }

    fn take(&mut self, kind: &Tok) -> Option<Token> {
        if self.at(kind) {
            Some(self.bump())
        } else {
            None
        }
    }

    fn error(&mut self, message: impl Into<String>) {
        let t = self.current();
        self.diagnostics.push(Diagnostic::new(
            codes::I0001,
            Severity::Error,
            message,
            self.path,
            t.line,
            t.column,
        ));
    }

    fn expect(&mut self, kind: Tok, what: &str) -> Token {
        if let Some(t) = self.take(&kind) {
            return t;
        }
        let mut msg = format!("expected {what}, found {}", self.current().kind);
        // The caller almost always wants the offending token in the message.
        msg.push_str(&format!(" on line {}", self.current().line));
        self.error(msg);
        self.current().clone()
    }

    fn expect_ident(&mut self, what: &str) -> String {
        match self.current().kind.clone() {
            Tok::Ident(name) => {
                self.bump();
                name
            }
            other => {
                self.error(format!("expected {what}, found {other}"));
                // Return a placeholder so parsing can continue deterministically.
                "_error".to_string()
            }
        }
    }

    fn doc_for_next_item(&self) -> String {
        // Doc comments attach when they are on the line(s) directly above the
        // declaration's first token.
        let line = self.current().line;
        let mut collected: Vec<&str> = Vec::new();
        for (l, text) in self.docs.iter().rev() {
            if *l < line && line - *l <= collected.len() as u32 + 1 {
                collected.push(text);
            } else if *l < line {
                break;
            }
        }
        collected.reverse();
        collected.join(" ")
    }

    fn parse_contract(&mut self) -> Option<Contract> {
        if !self.at_ident("nidl") {
            self.error("NIDL contracts must start with `nidl <version>;`");
            return None;
        }
        self.bump();
        let version = match self.current().kind.clone() {
            Tok::Int(major) => {
                self.bump();
                let mut out = major.to_string();
                if self.take(&Tok::Dot).is_some() {
                    if let Tok::Int(minor) = self.current().kind.clone() {
                        self.bump();
                        out.push('.');
                        out.push_str(&minor.to_string());
                    } else {
                        self.error("expected NIDL minor version after `.`");
                    }
                }
                out
            }
            other => {
                self.error(format!("expected NIDL version, found {other}"));
                return None;
            }
        };
        self.expect(Tok::Semi, "`;` after NIDL version");
        if version != crate::NIDL_VERSION {
            self.diagnostics.push(Diagnostic::new(
                codes::I0001,
                Severity::Error,
                format!(
                    "unsupported NIDL version `{version}`; this toolchain implements {}",
                    crate::NIDL_VERSION
                ),
                self.path,
                1,
                1,
            ));
        }
        if !self.at_ident("package") {
            self.error("expected `package <namespace>:<name>@<version>;`");
            return None;
        }
        self.bump();
        let namespace = self.expect_ident("package namespace");
        self.expect(Tok::Colon, "`:` between namespace and package name");
        let name = self.expect_ident("package name");
        self.expect(Tok::At, "`@` before package version");
        let pkg_version = self.parse_version();
        self.expect(Tok::Semi, "`;` after package declaration");

        let mut contract = Contract {
            nidl_version: version,
            package: Package {
                namespace,
                name,
                version: pkg_version,
            },
            ..Contract::empty()
        };

        while !self.at(&Tok::Eof) {
            let before = self.position;
            let doc = self.doc_for_next_item();
            if self.at_ident("record") {
                if let Some(r) = self.parse_record(doc) {
                    contract.records.push(r);
                }
            } else if self.at_ident("enum") {
                if let Some(e) = self.parse_enum(doc) {
                    contract.enums.push(e);
                }
            } else if self.at_ident("resource") {
                if let Some(r) = self.parse_resource(doc) {
                    contract.resources.push(r);
                }
            } else if self.at_ident("callback") {
                if let Some(c) = self.parse_callback(doc) {
                    contract.callbacks.push(c);
                }
            } else if self.at_ident("interface") {
                if let Some(i) = self.parse_interface(doc) {
                    contract.interfaces.push(i);
                }
            } else if self.at_ident("link") {
                if let Some(l) = self.parse_link() {
                    contract.links.push(l);
                }
            } else {
                self.error(format!(
                    "expected a declaration (`record`, `enum`, `resource`, `callback`, `interface`, `link`), found {}",
                    self.current().kind
                ));
                self.skip_to_declaration_boundary();
            }
            if self.position == before {
                self.bump();
            }
        }
        Some(contract)
    }

    fn parse_version(&mut self) -> String {
        let mut parts: Vec<String> = Vec::new();
        loop {
            match self.current().kind.clone() {
                Tok::Int(v) => {
                    parts.push(v.to_string());
                    self.bump();
                }
                Tok::Str(s) => {
                    // Tolerate `@ "1.0.0"` and validate it as a version.
                    self.bump();
                    if is_semver(&s) {
                        return s;
                    }
                    self.error(format!("`{s}` is not a SemVer version"));
                    return "0.0.0".into();
                }
                _ => break,
            }
            if self.take(&Tok::Dot).is_some() {
                continue;
            }
            break;
        }
        let v = parts.join(".");
        if !is_semver(&v) {
            self.error(format!(
                "`{v}` is not a SemVer version (expected `MAJOR.MINOR.PATCH`)"
            ));
            return "0.0.0".into();
        }
        v
    }

    fn parse_link(&mut self) -> Option<nexa_ffi::LinkDependency> {
        self.bump(); // link
        let name = match self.current().kind.clone() {
            Tok::Str(s) => {
                self.bump();
                s
            }
            Tok::Ident(s) => {
                self.bump();
                s
            }
            other => {
                self.error(format!("expected library name after `link`, found {other}"));
                self.skip_to_declaration_boundary();
                return None;
            }
        };
        let mut kind = nexa_ffi::LinkKind::Dynamic;
        if self.take(&Tok::LParen).is_some() {
            loop {
                let key = self.expect_ident("link option");
                self.expect(Tok::Eq, "`=` after link option");
                let value = match self.current().kind.clone() {
                    Tok::Str(s) | Tok::Ident(s) => {
                        self.bump();
                        s
                    }
                    other => {
                        self.error(format!("expected link option value, found {other}"));
                        String::new()
                    }
                };
                if key == "kind" {
                    match nexa_ffi::LinkKind::parse(&value) {
                        Some(k) => kind = k,
                        None => self.error(format!(
                            "unknown link kind `{value}` (expected `static`, `dynamic`, `framework`)"
                        )),
                    }
                } else if key != "path" {
                    self.error(format!("unknown link option `{key}`"));
                }
                if self.take(&Tok::Comma).is_none() {
                    break;
                }
            }
            self.expect(Tok::RParen, "`)` after link options");
        }
        self.expect(Tok::Semi, "`;` after link declaration");
        Some(nexa_ffi::LinkDependency {
            name,
            kind,
            path: None,
            span: None,
        })
    }

    fn parse_record(&mut self, doc: String) -> Option<Record> {
        let line = self.current().line;
        self.bump(); // record
        let name = self.expect_ident("record name");
        self.expect(Tok::LBrace, "`{` after record name");
        let mut fields = Vec::new();
        while !self.at(&Tok::RBrace) && !self.at(&Tok::Eof) {
            let before = self.position;
            let field_doc = self.doc_for_next_item();
            let field_name = self.expect_ident("field name");
            self.expect(Tok::Colon, "`:` after field name");
            let ty = self.parse_type();
            fields.push(Field {
                name: field_name,
                ty,
                doc: field_doc,
                line: self.current().line,
            });
            if self.take(&Tok::Comma).is_none() {
                break;
            }
            if self.position == before {
                self.bump();
            }
        }
        self.expect(Tok::RBrace, "`}` after record fields");
        Some(Record {
            c_name: name.clone(),
            name,
            fields,
            doc,
            line,
        })
    }

    fn parse_enum(&mut self, doc: String) -> Option<Enum> {
        let line = self.current().line;
        self.bump(); // enum
        let name = self.expect_ident("enum name");
        self.expect(Tok::LBrace, "`{` after enum name");
        let mut variants = Vec::new();
        let mut next_value = 0i64;
        while !self.at(&Tok::RBrace) && !self.at(&Tok::Eof) {
            let before = self.position;
            let variant_doc = self.doc_for_next_item();
            let variant_name = self.expect_ident("enum variant");
            let value = if self.take(&Tok::Eq).is_some() {
                match self.current().kind.clone() {
                    Tok::Int(v) => {
                        self.bump();
                        v
                    }
                    Tok::Dash => {
                        self.bump();
                        match self.current().kind.clone() {
                            Tok::Int(v) => {
                                self.bump();
                                -v
                            }
                            other => {
                                self.error(format!("expected integer after `-`, found {other}"));
                                next_value
                            }
                        }
                    }
                    other => {
                        self.error(format!("expected integer variant value, found {other}"));
                        next_value
                    }
                }
            } else {
                next_value
            };
            next_value = value.saturating_add(1);
            variants.push(EnumVariant {
                name: variant_name,
                value,
                doc: variant_doc,
            });
            if self.take(&Tok::Comma).is_none() {
                break;
            }
            if self.position == before {
                self.bump();
            }
        }
        self.expect(Tok::RBrace, "`}` after enum variants");
        Some(Enum {
            name,
            variants,
            doc,
            line,
        })
    }

    fn parse_resource(&mut self, doc: String) -> Option<Resource> {
        let line = self.current().line;
        self.bump();
        let name = self.expect_ident("resource name");
        self.expect(Tok::Semi, "`;` after resource declaration");
        Some(Resource { name, doc, line })
    }

    fn parse_callback(&mut self, doc: String) -> Option<Callback> {
        let line = self.current().line;
        self.bump();
        let name = self.expect_ident("callback name");
        self.expect(Tok::LBrace, "`{` after callback name");
        // Optional attributes such as `#[unregister = "unwatch", outlives_call]`.
        let mut outlives_call = false;
        let mut unregister = None;
        if self.at(&Tok::Hash) {
            let attrs = self.parse_attributes();
            for (key, value) in attrs {
                match key.as_str() {
                    "outlives_call" => outlives_call = true,
                    "unregister" => unregister = value,
                    other => self.error(format!("unknown callback attribute `{other}`")),
                }
            }
        }
        self.expect(Tok::LParen, "`(` before callback parameters");
        let params = self.parse_param_list();
        self.expect(Tok::Arrow, "`->` before callback result");
        let ret = self.parse_type();
        self.expect(Tok::Semi, "`;` after callback signature");
        self.expect(Tok::RBrace, "`}` after callback declaration");
        Some(Callback {
            name,
            params,
            ret,
            outlives_call,
            unregister,
            doc,
            line,
        })
    }

    fn parse_interface(&mut self, doc: String) -> Option<Interface> {
        let line = self.current().line;
        self.bump();
        let name = self.expect_ident("interface name");
        self.expect(Tok::At, "`@` before interface version");
        let version = self.parse_version();
        self.expect(Tok::LBrace, "`{` after interface version");
        let mut functions = Vec::new();
        while !self.at(&Tok::RBrace) && !self.at(&Tok::Eof) {
            let before = self.position;
            let fn_doc = self.doc_for_next_item();
            // Attributes may precede or follow `async`; both spellings mean the
            // same thing.
            let mut attrs: Vec<(String, Option<String>)> = Vec::new();
            if self.at(&Tok::Hash) {
                attrs = self.parse_attributes();
            }
            let is_async = if self.at_ident("async") {
                self.bump();
                true
            } else {
                false
            };
            if self.at(&Tok::Hash) {
                attrs.extend(self.parse_attributes());
            }
            let fn_line = self.current().line;
            let fn_name = self.expect_ident("function name");
            self.expect(Tok::LParen, "`(` before parameters");
            let params = self.parse_param_list();
            let ret = if self.take(&Tok::Arrow).is_some() {
                self.parse_type()
            } else {
                TypeRef::scalar(TypeKind::Unit)
            };
            self.expect(Tok::Semi, "`;` after function declaration");
            let mut symbol = None;
            let mut thread = nexa_ffi::ThreadConstraint::AnyThread;
            for (key, value) in attrs {
                match key.as_str() {
                    "symbol" => symbol = value,
                    "thread" => match value.as_deref().and_then(nexa_ffi::ThreadConstraint::parse) {
                        Some(t) => thread = t,
                        None => self.error(
                            "unknown thread constraint (expected `any`, `creator-thread`, `main-thread`, `blocking`)",
                        ),
                    },
                    other => self.error(format!("unknown function attribute `{other}`")),
                }
            }
            functions.push(Function {
                name: fn_name,
                symbol,
                params,
                ret,
                is_async,
                thread,
                doc: fn_doc,
                line: fn_line,
            });
            if self.position == before {
                self.bump();
            }
        }
        self.expect(Tok::RBrace, "`}` after interface");
        Some(Interface {
            name,
            version,
            functions,
            doc,
            line,
        })
    }

    fn parse_attributes(&mut self) -> Vec<(String, Option<String>)> {
        let mut out = Vec::new();
        while self.at(&Tok::Hash) {
            self.bump();
            self.expect(Tok::LBracket, "`[` after `#`");
            loop {
                let key = self.expect_ident("attribute name");
                let value = if self.take(&Tok::Eq).is_some() {
                    match self.current().kind.clone() {
                        Tok::Str(s) => {
                            self.bump();
                            Some(s)
                        }
                        Tok::Ident(s) => {
                            self.bump();
                            Some(s)
                        }
                        other => {
                            self.error(format!("expected attribute value, found {other}"));
                            None
                        }
                    }
                } else {
                    None
                };
                out.push((key, value));
                if self.take(&Tok::Comma).is_none() {
                    break;
                }
            }
            self.expect(Tok::RBracket, "`]` after attribute list");
        }
        out
    }

    fn parse_param_list(&mut self) -> Vec<Param> {
        let mut params = Vec::new();
        if self.take(&Tok::RParen).is_some() {
            return params;
        }
        loop {
            let before = self.position;
            let name = self.expect_ident("parameter name");
            self.expect(Tok::Colon, "`:` after parameter name");
            // `option<T>` parameters accept `null`.
            let ty = self.parse_type();
            let nullable = matches!(ty.kind, TypeKind::Option(_));
            params.push(Param { name, ty, nullable });
            if self.take(&Tok::Comma).is_none() {
                break;
            }
            if self.position == before {
                self.bump();
                break;
            }
        }
        self.expect(Tok::RParen, "`)` after parameter list");
        params
    }

    fn parse_type(&mut self) -> TypeRef {
        let ownership = match self.current().kind.clone() {
            Tok::Ident(s) => Ownership::parse(&s),
            _ => None,
        };
        if ownership.is_some() {
            self.bump();
        }
        let kind = self.parse_type_kind();
        TypeRef { ownership, kind }
    }

    fn parse_type_kind(&mut self) -> TypeKind {
        let name = match self.current().kind.clone() {
            Tok::LParen => {
                self.bump();
                self.expect(Tok::RParen, "`)` for unit type");
                return TypeKind::Unit;
            }
            Tok::Ident(s) => {
                self.bump();
                s
            }
            other => {
                self.error(format!("expected type, found {other}"));
                return TypeKind::Unit;
            }
        };
        match name.as_str() {
            "bool" => TypeKind::Bool,
            "i8" => TypeKind::I8,
            "i16" => TypeKind::I16,
            "i32" => TypeKind::I32,
            "i64" => TypeKind::I64,
            "isize" => TypeKind::Isize,
            "u8" => TypeKind::U8,
            "u16" => TypeKind::U16,
            "u32" => TypeKind::U32,
            "u64" => TypeKind::U64,
            "usize" => TypeKind::Usize,
            "f32" => TypeKind::F32,
            "f64" => TypeKind::F64,
            "string" => TypeKind::String,
            "bytes" => TypeKind::Bytes,
            "opaque" => TypeKind::Opaque(self.expect_ident("opaque type name")),
            "list" | "option" | "result" => {
                self.expect(Tok::Lt, "`<` before type argument");
                let inner = self.parse_type();
                match name.as_str() {
                    "list" => {
                        self.expect(Tok::Gt, "`>` after list element type");
                        TypeKind::List(Box::new(inner))
                    }
                    "option" => {
                        self.expect(Tok::Gt, "`>` after option type");
                        TypeKind::Option(Box::new(inner))
                    }
                    _ => {
                        self.expect(Tok::Comma, "`,` before result error type");
                        let err_name = self.expect_ident("result error type");
                        self.expect(Tok::Gt, "`>` after result types");
                        TypeKind::Result(Box::new(inner), err_name)
                    }
                }
            }
            "_error" => TypeKind::Unit,
            other => TypeKind::Named(other.to_string()),
        }
    }

    fn skip_to_declaration_boundary(&mut self) {
        while !self.at(&Tok::Eof) {
            if self.at(&Tok::Semi) {
                self.bump();
                return;
            }
            if self.at(&Tok::RBrace) {
                return;
            }
            if matches!(
                &self.current().kind,
                Tok::Ident(s) if matches!(
                    s.as_str(),
                    "record" | "enum" | "resource" | "callback" | "interface" | "link"
                )
            ) {
                return;
            }
            self.bump();
        }
    }
}

/// Validates the restricted SemVer shape used for package and interface
/// versions.
pub fn is_semver(text: &str) -> bool {
    let core = text.split(['-', '+']).next().unwrap_or(text);
    let parts: Vec<&str> = core.split('.').collect();
    parts.len() == 3
        && parts
            .iter()
            .all(|p| !p.is_empty() && p.chars().all(|c| c.is_ascii_digit()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn semver_shape() {
        assert!(is_semver("1.0.0"));
        assert!(is_semver("10.20.30-rc.1"));
        assert!(!is_semver("1.0"));
        assert!(!is_semver("v1.0.0"));
    }
}
