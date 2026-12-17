//! Hand-written Compact/Pro recursive-descent + Pratt parser.
//!
//! The parser shares one token stream and one AST for both surfaces. It is
//! total over lexer output: every recovery path consumes input, emits a stable
//! diagnostic, and materializes an explicit error node rather than inventing a
//! valid declaration.

use nexa_ast::*;
use nexa_diag::{Diagnostic, Diagnostics, Stage};
use nexa_lexer::{Lexed, lex};
use nexa_source::{FileId, Span};
use nexa_token::{Token, TokenKind};

/// Output of parsing one file.
#[derive(Clone, Debug)]
pub struct Parsed {
    /// Surface-neutral AST. `program.recovered` is true if recovery occurred.
    pub program: Program,
    /// Lexer and parser diagnostics in source order.
    pub diagnostics: Diagnostics,
    /// First unused [`NodeId`] after this parse; tooling that injects
    /// synthetic nodes into `program` must allocate ids from here upward to
    /// preserve per-program node-id uniqueness.
    pub next_node_id: u32,
}

/// Parses UTF-8 source with the requested syntax surface.
pub fn parse(file: FileId, source: &str, surface: Surface) -> Parsed {
    let lexed = lex(file, source);
    parse_lexed(file, source.len() as u32, surface, lexed)
}

/// Parses an already lexed source stream.
pub fn parse_lexed(file: FileId, end: u32, surface: Surface, lexed: Lexed) -> Parsed {
    let mut parser = Parser::new(file, end, surface, lexed.tokens);
    parser.diagnostics.extend(lexed.diagnostics);
    let program = parser.parse_program();
    Parsed {
        program,
        diagnostics: parser.diagnostics,
        next_node_id: parser.next_id,
    }
}

struct Parser {
    file: FileId,
    end: u32,
    surface: Surface,
    tokens: Vec<Token>,
    position: usize,
    next_id: u32,
    split_greater: Option<Span>,
    suppress_struct_literals: bool,
    diagnostics: Diagnostics,
    recovered: bool,
}

impl Parser {
    fn new(file: FileId, end: u32, surface: Surface, mut tokens: Vec<Token>) -> Self {
        if !matches!(tokens.last().map(|token| token.kind), Some(TokenKind::Eof)) {
            tokens.push(Token::new(TokenKind::Eof, Span::point(file, end), ""));
        }
        Self {
            file,
            end,
            surface,
            tokens,
            position: 0,
            next_id: 0,
            split_greater: None,
            suppress_struct_literals: false,
            diagnostics: Diagnostics::new(),
            recovered: false,
        }
    }

    fn parse_program(&mut self) -> Program {
        let mut items = Vec::new();
        self.skip_separators();
        while !self.at(TokenKind::Eof) {
            let before = self.position;
            let item = self.parse_item();
            if item.is_error() {
                self.recovered = true;
            }
            items.push(item);
            if self.position == before {
                self.bump();
                self.recovered = true;
            }
            if !self.at(TokenKind::Eof) && !self.at(TokenKind::Newline) && !self.at(TokenKind::Semi)
            {
                self.error_here("E0002", "expected a separator between top-level items");
                self.recover_item();
            }
            self.skip_separators();
        }
        Program {
            span: Span::new(self.file, 0, self.end),
            items,
            recovered: self.recovered || self.diagnostics.has_errors(),
        }
    }

    fn parse_item(&mut self) -> Item {
        let start = self.current_span().start.0;
        let attributes = self.parse_attributes();
        let visibility = if self.take_if(TokenKind::Pub).is_some()
            || self.take_if(TokenKind::Public).is_some()
        {
            Visibility::Public
        } else {
            Visibility::Private
        };
        let kind = match self.current_kind() {
            TokenKind::Async | TokenKind::Fn => ItemKind::Function(self.parse_function(true)),
            TokenKind::Struct => ItemKind::Struct(self.parse_struct()),
            TokenKind::Enum => ItemKind::Enum(self.parse_enum()),
            TokenKind::Trait => ItemKind::Trait(self.parse_trait()),
            TokenKind::Impl => ItemKind::Impl(self.parse_impl()),
            TokenKind::Type => ItemKind::TypeAlias(self.parse_type_alias()),
            TokenKind::Const => ItemKind::Const(self.parse_const_decl()),
            TokenKind::Mod | TokenKind::Module => ItemKind::Module(self.parse_module()),
            TokenKind::Use => ItemKind::Use(self.parse_use()),
            TokenKind::Extern => ItemKind::Extern(self.parse_extern()),
            _ if self.at_name("component") => {
                ItemKind::Component(self.parse_component())
            }
            _ => {
                self.error_here("E0002", "expected a declaration");
                self.recovered = true;
                self.recover_item();
                ItemKind::Error
            }
        };
        let end = self.previous_end(start);
        Item {
            id: self.id(),
            span: Span::new(self.file, start, end),
            attributes,
            visibility,
            kind,
        }
    }

    fn parse_attributes(&mut self) -> Vec<Attribute> {
        let mut attributes = Vec::new();
        loop {
            if !self.at(TokenKind::Hash) || !self.peek_kind(1, TokenKind::LBracket) {
                break;
            }
            let start = self.bump().span.start.0;
            self.expect(TokenKind::LBracket, "expected `[` after `#`");
            let path = self.parse_path_or_error("expected an attribute name");
            let mut arguments = Vec::new();
            if self.take_if(TokenKind::LParen).is_some() {
                self.skip_newlines();
                while !self.at(TokenKind::RParen) && !self.at(TokenKind::Eof) {
                    arguments.push(self.parse_attribute_argument());
                    if self.take_if(TokenKind::Comma).is_none() {
                        break;
                    }
                    self.skip_newlines();
                }
                self.expect(
                    TokenKind::RParen,
                    "expected `)` to close attribute arguments",
                );
            }
            let close = self.expect(TokenKind::RBracket, "expected `]` to close attribute");
            attributes.push(Attribute {
                span: Span::new(
                    self.file,
                    start,
                    close.span.end.0.max(self.current_span().start.0),
                ),
                path,
                arguments,
            });
            self.skip_newlines();
        }
        attributes
    }

    fn parse_attribute_argument(&mut self) -> AttributeArgument {
        let path = self.parse_path_or_error("expected an attribute argument");
        let value = if self.take_if(TokenKind::Eq).is_some() {
            Some(self.parse_attribute_value())
        } else if self.take_if(TokenKind::LParen).is_some() {
            Some(AttributeValue::Nested(
                self.parse_attribute_arguments_after_open(),
            ))
        } else {
            None
        };
        AttributeArgument { path, value }
    }

    fn parse_attribute_arguments_after_open(&mut self) -> Vec<AttributeArgument> {
        let mut arguments = Vec::new();
        self.skip_newlines();
        while !self.at(TokenKind::RParen) && !self.at(TokenKind::Eof) {
            arguments.push(self.parse_attribute_argument());
            if self.take_if(TokenKind::Comma).is_none() {
                break;
            }
            self.skip_newlines();
        }
        self.expect(
            TokenKind::RParen,
            "expected `)` in nested attribute arguments",
        );
        arguments
    }

    fn parse_attribute_value(&mut self) -> AttributeValue {
        let token = self.bump();
        match token.kind {
            TokenKind::True => AttributeValue::Bool(true),
            TokenKind::False => AttributeValue::Bool(false),
            TokenKind::String => AttributeValue::String(token.text),
            TokenKind::Int => AttributeValue::Int(token.text),
            TokenKind::Identifier => AttributeValue::Name(token.text),
            _ => {
                self.error_at(
                    token.span,
                    "E0002",
                    "expected an attribute name, string, integer, or boolean value",
                );
                AttributeValue::Name("<error>".to_string())
            }
        }
    }

    fn parse_function(&mut self, with_body: bool) -> Function {
        let is_async = self.take_if(TokenKind::Async).is_some();
        self.expect(TokenKind::Fn, "expected `fn`");
        let name = self.parse_name("expected function name");
        let generics = self.parse_generic_params();
        self.expect(TokenKind::LParen, "expected `(` after function name");
        let params = self.parse_params();
        self.expect(TokenKind::RParen, "expected `)` after parameters");
        let return_type = if self.take_if(TokenKind::Arrow).is_some() {
            Some(self.parse_type_or_error("expected a return type"))
        } else {
            if !with_body || self.surface.pro() {
                self.error_here(
                    "E0002",
                    if with_body {
                        "Pro functions require an explicit `->` return type"
                    } else {
                        "function signatures require an explicit `->` return type"
                    },
                );
                self.recovered = true;
            }
            None
        };
        let where_clause = self.parse_where_clause();
        let body = if with_body {
            if self.take_if(TokenKind::Eq).is_some() {
                if self.surface.pro() {
                    self.error_here("E0002", "Pro functions require a braced body");
                }
                Some(FunctionBody::Expression(self.parse_expr()))
            } else if self.at(TokenKind::LBrace) {
                Some(FunctionBody::Block(self.parse_block()))
            } else {
                self.error_here("E0002", "expected `=` expression or function body");
                self.recovered = true;
                None
            }
        } else {
            None
        };
        Function {
            attributes: Vec::new(),
            visibility: Visibility::Private,
            is_async,
            name,
            generics,
            params,
            return_type,
            where_clause,
            body,
        }
    }

    fn parse_function_signature(&mut self) -> Function {
        self.parse_function(false)
    }

    fn parse_params(&mut self) -> Vec<Param> {
        let mut params = Vec::new();
        self.skip_newlines();
        while !self.at(TokenKind::RParen) && !self.at(TokenKind::Eof) {
            let start = self.current_span().start.0;
            let mut mode = ParamMode::Borrow;
            let mut explicit_mode = false;
            if self.at_name("borrow") && !self.peek_kind(1, TokenKind::Colon) {
                self.bump();
                explicit_mode = true;
            } else if self.take_if(TokenKind::Mut).is_some() {
                mode = ParamMode::Mut;
                explicit_mode = true;
            } else if self.take_if(TokenKind::Take).is_some() {
                mode = ParamMode::Take;
                explicit_mode = true;
            }
            let receiver = self.at(TokenKind::SelfKw);
            if receiver && self.surface.pro() && !explicit_mode {
                self.error_here("E0002", "Pro receivers require an explicit ownership mode");
            }
            let pattern = if receiver {
                let token = self.bump();
                Pattern {
                    span: token.span,
                    kind: PatternKind::Binding {
                        name: "self".to_string(),
                        mutable: mode == ParamMode::Mut,
                    },
                }
            } else {
                self.parse_pattern()
            };
            let ty = if receiver {
                Type {
                    span: pattern.span,
                    kind: TypeKind::Path(Path {
                        span: pattern.span,
                        absolute: false,
                        segments: vec!["Self".to_string()],
                        generic_args: Vec::new(),
                        turbofish: false,
                    }),
                }
            } else {
                self.expect(TokenKind::Colon, "expected `:` and parameter type");
                self.parse_type_or_error("expected parameter type")
            };
            params.push(Param {
                span: Span::new(self.file, start, ty.span.end.0),
                mode,
                pattern,
                ty,
                receiver,
            });
            if self.take_if(TokenKind::Comma).is_none() {
                break;
            }
            self.skip_newlines();
        }
        params
    }

    fn parse_struct(&mut self) -> StructDecl {
        self.expect(TokenKind::Struct, "expected `struct`");
        let name = self.parse_name("expected struct name");
        let generics = self.parse_generic_params();
        let where_clause = self.parse_where_clause();
        self.expect(TokenKind::LBrace, "expected `{` in struct declaration");
        let fields = self.parse_fields();
        self.expect(TokenKind::RBrace, "expected `}` after struct fields");
        StructDecl {
            name,
            generics,
            where_clause,
            fields,
        }
    }

    fn parse_fields(&mut self) -> Vec<Field> {
        let mut fields = Vec::new();
        self.skip_separators();
        while !self.at(TokenKind::RBrace) && !self.at(TokenKind::Eof) {
            let start = self.current_span().start.0;
            let visibility = if self.take_if(TokenKind::Pub).is_some()
                || self.take_if(TokenKind::Public).is_some()
            {
                Visibility::Public
            } else {
                Visibility::Private
            };
            let name = self.parse_name("expected field name");
            self.expect(TokenKind::Colon, "expected `:` after field name");
            let ty = self.parse_type_or_error("expected field type");
            let end = ty.span.end.0;
            fields.push(Field {
                span: Span::new(self.file, start, end),
                visibility,
                name,
                ty,
            });
            if self.take_if(TokenKind::Comma).is_none() && !self.at(TokenKind::RBrace) {
                self.error_here("E0002", "expected `,` between fields");
                self.recover_list(TokenKind::RBrace, TokenKind::Comma);
            }
            self.skip_separators();
        }
        fields
    }

    fn parse_enum(&mut self) -> EnumDecl {
        self.expect(TokenKind::Enum, "expected `enum`");
        let name = self.parse_name("expected enum name");
        let generics = self.parse_generic_params();
        let where_clause = self.parse_where_clause();
        self.expect(TokenKind::LBrace, "expected `{` in enum declaration");
        self.skip_separators();
        let mut variants = Vec::new();
        while !self.at(TokenKind::RBrace) && !self.at(TokenKind::Eof) {
            let start = self.current_span().start.0;
            let name = self.parse_name("expected enum variant name");
            let mut tuple_fields = Vec::new();
            let mut record_fields = Vec::new();
            let mut end = self.previous_end(start);
            if self.take_if(TokenKind::LParen).is_some() {
                self.skip_newlines();
                while !self.at(TokenKind::RParen) && !self.at(TokenKind::Eof) {
                    tuple_fields.push(self.parse_type_or_error("expected variant payload type"));
                    if self.take_if(TokenKind::Comma).is_none() {
                        break;
                    }
                    self.skip_newlines();
                }
                let close = self.expect(TokenKind::RParen, "expected `)` after variant payload");
                end = close.span.end.0;
            } else if self.take_if(TokenKind::LBrace).is_some() {
                record_fields = self.parse_fields();
                let close = self.expect(TokenKind::RBrace, "expected `}` after variant fields");
                end = close.span.end.0;
            }
            variants.push(Variant {
                span: Span::new(self.file, start, end),
                name,
                tuple_fields,
                record_fields,
            });
            if self.take_if(TokenKind::Comma).is_none() && !self.at(TokenKind::RBrace) {
                self.error_here("E0002", "expected `,` between enum variants");
                self.recover_list(TokenKind::RBrace, TokenKind::Comma);
            }
            self.skip_separators();
        }
        self.expect(TokenKind::RBrace, "expected `}` after enum declaration");
        EnumDecl {
            name,
            generics,
            where_clause,
            variants,
        }
    }

    fn parse_trait(&mut self) -> TraitDecl {
        self.expect(TokenKind::Trait, "expected `trait`");
        let name = self.parse_name("expected trait name");
        let generics = self.parse_generic_params();
        let where_clause = self.parse_where_clause();
        self.expect(TokenKind::LBrace, "expected `{` in trait declaration");
        let mut items = Vec::new();
        self.skip_separators();
        while !self.at(TokenKind::RBrace) && !self.at(TokenKind::Eof) {
            let attributes = self.parse_attributes();
            let visibility = if self.take_if(TokenKind::Pub).is_some()
                || self.take_if(TokenKind::Public).is_some()
            {
                Visibility::Public
            } else {
                Visibility::Private
            };
            let item = match self.current_kind() {
                TokenKind::Fn => {
                    let mut function = self.parse_function_signature();
                    function.attributes = attributes;
                    function.visibility = visibility;
                    TraitItem::Function(function)
                }
                TokenKind::Const => {
                    let mut constant = self.parse_const_signature();
                    constant.attributes = attributes;
                    constant.visibility = visibility;
                    TraitItem::Const(constant)
                }
                _ => {
                    self.error_here("E0002", "expected trait function or associated constant");
                    self.recover_list(TokenKind::RBrace, TokenKind::Semi);
                    TraitItem::Error
                }
            };
            items.push(item);
            self.expect_member_separator();
            self.skip_separators();
        }
        self.expect(TokenKind::RBrace, "expected `}` after trait");
        TraitDecl {
            name,
            generics,
            where_clause,
            items,
        }
    }

    fn parse_const_signature(&mut self) -> ConstDecl {
        self.expect(TokenKind::Const, "expected `const`");
        let name = self.parse_name("expected associated constant name");
        self.expect(
            TokenKind::Colon,
            "expected `:` after associated constant name",
        );
        let ty = self.parse_type_or_error("expected associated constant type");
        ConstDecl {
            attributes: Vec::new(),
            visibility: Visibility::Private,
            name,
            ty: Some(ty),
            value: None,
        }
    }

    fn parse_impl(&mut self) -> ImplDecl {
        self.expect(TokenKind::Impl, "expected `impl`");
        let generics = self.parse_generic_params();
        let first = self.parse_type_or_error("expected type after `impl`");
        let (trait_type, self_type) = if self.take_if(TokenKind::For).is_some() {
            (
                Some(first),
                self.parse_type_or_error("expected implemented type after `for`"),
            )
        } else {
            (None, first)
        };
        let where_clause = self.parse_where_clause();
        self.expect(TokenKind::LBrace, "expected `{` in impl block");
        let mut items = Vec::new();
        self.skip_separators();
        while !self.at(TokenKind::RBrace) && !self.at(TokenKind::Eof) {
            let attributes = self.parse_attributes();
            let visibility = if self.take_if(TokenKind::Pub).is_some()
                || self.take_if(TokenKind::Public).is_some()
            {
                Visibility::Public
            } else {
                Visibility::Private
            };
            let item = match self.current_kind() {
                TokenKind::Async | TokenKind::Fn => {
                    let mut function = self.parse_function(true);
                    function.attributes = attributes;
                    function.visibility = visibility;
                    ImplItem::Function(function)
                }
                TokenKind::Const => {
                    let mut constant = self.parse_const_decl();
                    constant.attributes = attributes;
                    constant.visibility = visibility;
                    ImplItem::Const(constant)
                }
                _ => {
                    self.error_here("E0002", "expected impl function or associated constant");
                    self.recover_list(TokenKind::RBrace, TokenKind::Semi);
                    ImplItem::Error
                }
            };
            items.push(item);
            self.skip_separators();
        }
        self.expect(TokenKind::RBrace, "expected `}` after impl block");
        ImplDecl {
            generics,
            self_type,
            trait_type,
            where_clause,
            items,
        }
    }

    fn parse_type_alias(&mut self) -> TypeAlias {
        self.expect(TokenKind::Type, "expected `type`");
        let name = self.parse_name("expected type alias name");
        let generics = self.parse_generic_params();
        let where_clause = self.parse_where_clause();
        self.expect(TokenKind::Eq, "expected `=` in type alias");
        let target = self.parse_type_or_error("expected aliased type");
        self.take_if(TokenKind::Semi);
        TypeAlias {
            name,
            generics,
            where_clause,
            target,
        }
    }

    fn parse_const_decl(&mut self) -> ConstDecl {
        self.expect(TokenKind::Const, "expected `const`");
        let name = self.parse_name("expected constant name");
        let ty = if self.take_if(TokenKind::Colon).is_some() {
            Some(self.parse_type_or_error("expected constant type"))
        } else {
            None
        };
        self.expect(TokenKind::Eq, "expected `=` in constant declaration");
        let value = self.parse_const_expr();
        ConstDecl {
            attributes: Vec::new(),
            visibility: Visibility::Private,
            name,
            ty,
            value: Some(value),
        }
    }

    fn parse_module(&mut self) -> ModuleDecl {
        if self.at(TokenKind::Mod) || self.at(TokenKind::Module) {
            self.bump();
        } else {
            self.error_here("E0002", "expected `mod` or `module`");
        }
        let name = self.parse_name("expected module name");
        if self.take_if(TokenKind::Semi).is_some() {
            return ModuleDecl { name, body: None };
        }
        self.expect(TokenKind::LBrace, "expected `;` or module body");
        let mut items = Vec::new();
        self.skip_separators();
        while !self.at(TokenKind::RBrace) && !self.at(TokenKind::Eof) {
            let before = self.position;
            items.push(self.parse_item());
            if self.position == before {
                self.bump();
            }
            self.skip_separators();
        }
        self.expect(TokenKind::RBrace, "expected `}` after module");
        ModuleDecl {
            name,
            body: Some(items),
        }
    }

    fn parse_use(&mut self) -> UseDecl {
        self.expect(TokenKind::Use, "expected `use`");
        let path = self.parse_path_or_error("expected import path");
        let mut alias = None;
        if self.take_if(TokenKind::As).is_some() {
            alias = Some(self.parse_name("expected import alias"));
        }
        let mut group = Vec::new();
        if self.take_if(TokenKind::ColonColon).is_some() {
            self.expect(TokenKind::LBrace, "expected `{` in grouped import");
            self.skip_newlines();
            while !self.at(TokenKind::RBrace) && !self.at(TokenKind::Eof) {
                let name = self.parse_name("expected imported name");
                let item_alias = if self.take_if(TokenKind::As).is_some() {
                    Some(self.parse_name("expected import alias"))
                } else {
                    None
                };
                group.push(UseName {
                    name,
                    alias: item_alias,
                });
                if self.take_if(TokenKind::Comma).is_none() {
                    break;
                }
                self.skip_newlines();
            }
            self.expect(TokenKind::RBrace, "expected `}` after grouped import");
        }
        self.expect(TokenKind::Semi, "expected `;` after import");
        UseDecl { path, alias, group }
    }

    fn parse_extern(&mut self) -> ExternBlock {
        self.expect(TokenKind::Extern, "expected `extern`");
        let abi = self.bump_text_if(TokenKind::String).unwrap_or_else(|| {
            self.error_here("E0002", "expected ABI string after `extern`");
            String::new()
        });
        self.expect(TokenKind::LBrace, "expected `{` after extern ABI");
        let mut functions = Vec::new();
        self.skip_separators();
        while !self.at(TokenKind::RBrace) && !self.at(TokenKind::Eof) {
            let item_start = self.position;
            let visibility = if self.take_if(TokenKind::Pub).is_some()
                || self.take_if(TokenKind::Public).is_some()
            {
                Visibility::Public
            } else {
                Visibility::Private
            };
            if !self.at(TokenKind::Fn) {
                self.error_here("E0002", "expected foreign function declaration");
                // Recover: skip the offending token (or to `;`) and continue so
                // malformed extern blocks always make progress.
                while !self.at(TokenKind::Eof)
                    && !self.at(TokenKind::RBrace)
                    && !self.at(TokenKind::Semi)
                {
                    self.bump();
                }
                self.take_if(TokenKind::Semi);
                self.skip_separators();
                if self.position == item_start {
                    self.bump();
                }
                continue;
            }
            self.expect(TokenKind::Fn, "expected foreign function declaration");
            let name = self.parse_name("expected foreign function name");
            self.expect(TokenKind::LParen, "expected `(` in foreign function");
            let mut params = Vec::new();
            self.skip_newlines();
            while !self.at(TokenKind::RParen) && !self.at(TokenKind::Eof) {
                let before = self.position;
                let parameter_name = self.parse_name("expected ABI parameter name");
                self.expect(TokenKind::Colon, "expected `:` after ABI parameter name");
                let ty = self.parse_type_or_error("expected ABI parameter type");
                params.push(AbiParam {
                    name: parameter_name,
                    ty,
                });
                if self.take_if(TokenKind::Comma).is_none() {
                    break;
                }
                self.skip_newlines();
                if self.position == before {
                    // Malformed parameter list: guarantee forward progress.
                    self.bump();
                }
            }
            self.expect(TokenKind::RParen, "expected `)` in foreign function");
            self.expect(TokenKind::Arrow, "expected `->` in foreign function");
            let return_type = self.parse_type_or_error("expected foreign return type");
            self.expect(TokenKind::Semi, "expected `;` after foreign function");
            functions.push(ExternFunction {
                visibility,
                name,
                params,
                return_type,
            });
            self.skip_separators();
        }
        self.expect(TokenKind::RBrace, "expected `}` after extern block");
        ExternBlock { abi, functions }
    }

    // =================================================================
    // UI component parsing (Phase 09 — 9A.1.1 Compact, 9A.1.2 Pro)
    // =================================================================
    //
    // Both surfaces share these parse functions and the shared AST. The
    // Pro-specific rules of `UI_LANGUAGE.md` §3.1/§3.2 are enforced only when
    // `self.surface.pro()`; Compact (and Mixed) behavior is unchanged.

    /// Parse a component declaration.
    ///
    /// `component Name<T: Bound>(props...) [where ...] { body }`
    /// or (Compact only) `component Name(...) = view_node`
    fn parse_component(&mut self) -> ComponentDecl {
        debug_assert!(self.at_name("component"));
        self.bump(); // consume contextual `component`
        let name = self.parse_name("expected component name");
        let generics = self.parse_generic_params();
        self.expect(TokenKind::LParen, "expected `(` after component name");
        let properties = self.parse_prop_params();
        self.expect(TokenKind::RParen, "expected `)` after component properties");
        let where_clause = self.parse_where_clause();
        let body = if self.take_if(TokenKind::Eq).is_some() {
            if self.surface.pro() {
                // §3.1: Pro has no `= view_node` short form; a braced body
                // with a `view` member is required.
                self.error_here(
                    "E0002",
                    "Pro components require a braced body with a `view` member; the `= view_node` short form is Compact-only",
                );
            }
            ComponentBody::Short(self.parse_view_node())
        } else {
            ComponentBody::Full(self.parse_component_body())
        };
        ComponentDecl {
            name,
            generics,
            properties,
            where_clause,
            body,
        }
    }

    /// Parse property parameters inside `component Name(...)`.
    fn parse_prop_params(&mut self) -> Vec<PropParam> {
        let mut params = Vec::new();
        self.skip_newlines();
        while !self.at(TokenKind::RParen) && !self.at(TokenKind::Eof) {
            let start = self.current_span().start.0;
            let mut mode = PropMode::Borrow;
            if self.at_name("borrow") {
                self.bump();
                mode = PropMode::Borrow;
            } else if self.take_if(TokenKind::Take).is_some() {
                mode = PropMode::Take;
            } else if self.at(TokenKind::Mut) {
                // E1013: mut is not allowed on component properties.
                self.error_here(
                    "E1013",
                    "component properties may be `borrow` or `take`, not `mut`",
                );
                self.bump(); // consume `mut`
                mode = PropMode::Borrow;
            }
            let prop_name = self.parse_name("expected property name");
            self.expect(TokenKind::Colon, "expected `:` after property name");
            let ty = self.parse_type_or_error("expected property type");
            let end = ty.span.end.0;
            params.push(PropParam {
                span: Span::new(self.file, start, end),
                mode,
                name: prop_name,
                ty,
            });
            if self.take_if(TokenKind::Comma).is_none() {
                break;
            }
            self.skip_newlines();
        }
        params
    }

    /// Parse the braced body of a component: `{ members... view { ... } }`.
    fn parse_component_body(&mut self) -> ComponentBodyFull {
        let open = self.expect(TokenKind::LBrace, "expected `{` to open component body");
        let body_start = open.span.start.0;
        self.skip_separators();
        let mut members = Vec::new();
        // Parse members (state, let, hooks) until we see `view`.
        while !self.at(TokenKind::RBrace) && !self.at(TokenKind::Eof) {
            if self.at_name("view") {
                break;
            }
            if self.at_name("state") {
                members.push(ComponentMember::State(self.parse_state_decl()));
            } else if self.at(TokenKind::Let) {
                members.push(ComponentMember::Let(self.parse_let_statement()));
                if self.surface.pro() {
                    // Pro member terminator rule (§3.1): `let` members end
                    // with `;`, as Pro `let_stmt` does.
                    self.require_statement_separator();
                }
            } else if self.at_name("on") {
                members.push(ComponentMember::Hook(self.parse_hook_decl()));
            } else {
                self.error_here(
                    "E0002",
                    "expected `state`, `let`, `on` hook, or `view` in component body",
                );
                self.recovered = true;
                // Skip the offending token.
                self.bump();
            }
            if self.surface.pro() {
                self.skip_newlines();
            } else {
                self.skip_separators();
            }
        }
        // Parse the view member.
        let view = self.parse_view_member();
        self.skip_separators();
        let close_end = self.current_span().start.0;
        self.expect(TokenKind::RBrace, "expected `}` to close component body");
        let body_end = self.previous_end(body_start);
        ComponentBodyFull {
            span: Span::new(self.file, body_start, body_end.max(close_end)),
            members,
            view,
        }
    }

    /// Parse a `state` declaration.
    ///
    /// Compact: `state NAME [: type] = expr`
    /// Pro:     `state NAME : type = expr ;`   (§3.1/§3.2)
    fn parse_state_decl(&mut self) -> StateDecl {
        debug_assert!(self.at_name("state"));
        let start = self.current_span().start.0;
        self.bump(); // consume `state`
        let name = self.parse_name("expected state name");
        let ty = if self.take_if(TokenKind::Colon).is_some() {
            Some(self.parse_type_or_error("expected state type"))
        } else {
            if self.surface.pro() {
                // §3.1: Pro requires an explicit state type.
                self.error_here("E0002", "Pro state declarations require an explicit `: type`");
            }
            None
        };
        self.expect(TokenKind::Eq, "expected `=` in state declaration");
        let initializer = self.parse_expr();
        let mut end = initializer.span.end.0;
        if self.surface.pro() {
            // §3.1: `state` members are terminated by `;` in Pro.
            if self.take_if(TokenKind::Semi).is_some() {
                end = self.previous_end(end);
            } else {
                self.error_at(
                    initializer.span,
                    "E0002",
                    "Pro state declarations require a trailing `;`",
                );
            }
        }
        StateDecl {
            id: self.id(),
            span: Span::new(self.file, start, end),
            name,
            ty,
            initializer,
        }
    }

    /// Parse a lifecycle hook: `on mount { ... }`, `on update { ... }`, `on unmount { ... }`.
    fn parse_hook_decl(&mut self) -> HookDecl {
        debug_assert!(self.at_name("on"));
        let start = self.current_span().start.0;
        self.bump(); // consume `on`
        let kind = if self.at_name("mount") {
            self.bump();
            HookKind::Mount
        } else if self.at_name("update") {
            self.bump();
            HookKind::Update
        } else if self.at_name("unmount") {
            self.bump();
            HookKind::Unmount
        } else {
            self.error_here("E0002", "expected `mount`, `update`, or `unmount` after `on`");
            self.recovered = true;
            HookKind::Mount
        };
        let body = self.parse_block();
        let end = body.span.end.0;
        HookDecl {
            id: self.id(),
            span: Span::new(self.file, start, end),
            kind,
            body,
        }
    }

    /// Parse the `view` member: `view { ... }`.
    fn parse_view_member(&mut self) -> ViewBlock {
        if !self.at_name("view") {
            self.error_here("E0002", "component body must end with a `view` block");
            self.recovered = true;
            // Return an empty view block as recovery.
            let span = self.current_span();
            return ViewBlock {
                id: self.id(),
                span,
                entries: Vec::new(),
            };
        }
        self.bump(); // consume `view`
        self.parse_view_block()
    }

    /// Parse a view block: `{ entries... }`.
    fn parse_view_block(&mut self) -> ViewBlock {
        let open = self.expect(TokenKind::LBrace, "expected `{` to open view block");
        let start = open.span.start.0;
        self.skip_separators();
        let mut entries = Vec::new();
        while !self.at(TokenKind::RBrace) && !self.at(TokenKind::Eof) {
            let before = self.position;
            entries.push(self.parse_view_entry());
            if self.surface.pro() {
                // §3.2: every view entry is terminated by `;` in Pro (the
                // Pro replacement for the Compact separator rule 4).
                if self.take_if(TokenKind::Semi).is_none() {
                    self.error_here("E0002", "Pro view entries require a trailing `;`");
                }
                self.skip_newlines();
                if self.position == before {
                    // Always make progress on malformed Pro input.
                    self.bump();
                    self.recovered = true;
                }
            } else {
                self.skip_separators();
            }
        }
        let close = self.expect(TokenKind::RBrace, "expected `}` to close view block");
        let end = close.span.end.0;
        ViewBlock {
            id: self.id(),
            span: Span::new(self.file, start, end),
            entries,
        }
    }

    /// Parse one entry in a view block: a let statement or a view node.
    fn parse_view_entry(&mut self) -> ViewEntry {
        if self.at(TokenKind::Let) {
            ViewEntry::Let(self.parse_let_statement())
        } else {
            ViewEntry::Node(self.parse_view_node())
        }
    }

    /// Parse a view node: element, if, for, match, or embed.
    fn parse_view_node(&mut self) -> ViewNode {
        if self.at(TokenKind::If) {
            ViewNode::If(self.parse_view_if())
        } else if self.at(TokenKind::For) {
            ViewNode::For(self.parse_view_for())
        } else if self.at(TokenKind::Match) {
            ViewNode::Match(self.parse_view_match())
        } else if self.at(TokenKind::LBrace) {
            ViewNode::Embed(self.parse_view_embed())
        } else if self.at(TokenKind::Identifier) || self.at(TokenKind::ColonColon) {
            ViewNode::Element(self.parse_element())
        } else {
            self.error_here("E0002", "expected a view element, `if`, `for`, `match`, or `{ expr }`");
            self.recovered = true;
            self.bump();
            ViewNode::Error
        }
    }

    /// Parse an element: `Path(args) { children }` or `Path { children }` or `Path(args)`.
    fn parse_element(&mut self) -> Element {
        let start = self.current_span().start.0;
        let path = self.parse_path_or_error("expected element name");
        let mut properties = Vec::new();
        let mut children = None;

        if self.at(TokenKind::LParen) {
            // Element with properties: `Name(prop_args)`.
            self.bump(); // consume `(`
            self.skip_newlines();
            while !self.at(TokenKind::RParen) && !self.at(TokenKind::Eof) {
                properties.push(self.parse_prop_arg());
                if self.take_if(TokenKind::Comma).is_none() {
                    break;
                }
                self.skip_newlines();
            }
            self.expect(TokenKind::RParen, "expected `)` after element properties");
        }

        // Optional children block: `{ ... }` on the same line.
        // Per disambiguation rule 2: `{` on the same logical line is children;
        // for Compact, we accept `{` regardless of line position here.
        if self.at(TokenKind::LBrace) {
            children = Some(self.parse_view_block());
        }

        let end = if let Some(ref ch) = children {
            ch.span.end.0
        } else if !properties.is_empty() {
            self.previous_end(start)
        } else {
            path.span.end.0
        };

        Element {
            id: self.id(),
            span: Span::new(self.file, start, end),
            path,
            properties,
            children,
        }
    }

    /// Parse a property argument: `name: expr` or `name` (shorthand).
    fn parse_prop_arg(&mut self) -> PropArg {
        let start = self.current_span().start.0;
        let name = self.parse_name("expected property name");
        let (value, shorthand) = if self.take_if(TokenKind::Colon).is_some() {
            (self.parse_expr(), false)
        } else {
            if self.surface.pro() {
                // §3.1 / §3.2 and invalid example X-25: Pro property
                // arguments require `name: expr`; there is no shorthand.
                self.error_here("E0002", "Pro property arguments require `name: expr`");
            }
            // Shorthand: `name` ≡ `name: name`.
            let expr = Expr {
                id: self.id(),
                span: Span::new(self.file, start, self.previous_end(start)),
                kind: ExprKind::Path(Path {
                    span: Span::new(self.file, start, self.previous_end(start)),
                    absolute: false,
                    segments: vec![name.clone()],
                    generic_args: Vec::new(),
                    turbofish: false,
                }),
            };
            (expr, true)
        };
        let end = value.span.end.0;
        PropArg {
            span: Span::new(self.file, start, end),
            name,
            value,
            shorthand,
        }
    }

    /// Parse `if cond { ... } else { ... }` in view position.
    fn parse_view_if(&mut self) -> ViewIf {
        let start = self.current_span().start.0;
        self.expect(TokenKind::If, "expected `if`");
        let condition = self.parse_expr_before_block();
        let then_block = self.parse_view_block();
        let else_branch = if self.at(TokenKind::Else) {
            self.bump(); // consume `else`
            if self.at(TokenKind::LBrace) {
                Some(ViewElseBranch::Block(self.parse_view_block()))
            } else if self.at(TokenKind::If) {
                Some(ViewElseBranch::If(Box::new(self.parse_view_if())))
            } else {
                self.error_here("E0002", "expected `{` or `if` after `else`");
                self.recovered = true;
                None
            }
        } else {
            None
        };
        let end = match &else_branch {
            Some(ViewElseBranch::Block(vb)) => vb.span.end.0,
            Some(ViewElseBranch::If(vi)) => vi.span.end.0,
            None => then_block.span.end.0,
        };
        ViewIf {
            id: self.id(),
            span: Span::new(self.file, start, end),
            condition,
            then_block,
            else_branch,
        }
    }

    /// Parse `for pat in expr [key expr] { ... }` in view position.
    fn parse_view_for(&mut self) -> ViewFor {
        let start = self.current_span().start.0;
        self.expect(TokenKind::For, "expected `for`");
        let pattern = self.parse_pattern();
        self.expect(TokenKind::In, "expected `in` in for expression");
        let iterator = self.parse_expr_before_block();
        let key = if self.at_name("key") {
            self.bump(); // consume contextual `key`
            Some(self.parse_expr_before_block())
        } else {
            None
        };
        let body = self.parse_view_block();
        let end = body.span.end.0;
        ViewFor {
            id: self.id(),
            span: Span::new(self.file, start, end),
            pattern,
            iterator,
            key,
            body,
        }
    }

    /// Parse `match expr { arms... }` in view position.
    fn parse_view_match(&mut self) -> ViewMatch {
        let start = self.current_span().start.0;
        self.expect(TokenKind::Match, "expected `match`");
        let scrutinee = self.parse_expr_before_block();
        self.expect(TokenKind::LBrace, "expected `{` after match expression");
        self.skip_separators();
        let mut arms = Vec::new();
        while !self.at(TokenKind::RBrace) && !self.at(TokenKind::Eof) {
            arms.push(self.parse_view_match_arm());
            self.take_if(TokenKind::Comma);
            self.skip_separators();
        }
        let close = self.expect(TokenKind::RBrace, "expected `}` to close match");
        let end = close.span.end.0;
        ViewMatch {
            id: self.id(),
            span: Span::new(self.file, start, end),
            scrutinee,
            arms,
        }
    }

    /// Parse one arm of a view match: `pattern [if guard] => body`.
    fn parse_view_match_arm(&mut self) -> ViewMatchArm {
        let start = self.current_span().start.0;
        let pattern = self.parse_pattern();
        let guard = if self.at(TokenKind::If) {
            self.bump();
            Some(self.parse_expr_before_block())
        } else {
            None
        };
        self.expect(TokenKind::FatArrow, "expected `=>` in match arm");
        let body = if self.at(TokenKind::LBrace) {
            ViewArmBody::Block(self.parse_view_block())
        } else {
            ViewArmBody::Node(self.parse_view_node())
        };
        let end = match &body {
            ViewArmBody::Block(vb) => vb.span.end.0,
            ViewArmBody::Node(node) => match node {
                ViewNode::Element(e) => e.span.end.0,
                ViewNode::If(vi) => vi.span.end.0,
                ViewNode::For(vf) => vf.span.end.0,
                ViewNode::Match(vm) => vm.span.end.0,
                ViewNode::Embed(ve) => ve.span.end.0,
                ViewNode::Error => self.previous_end(start),
            },
        };
        ViewMatchArm {
            span: Span::new(self.file, start, end),
            pattern,
            guard,
            body,
        }
    }

    /// Parse `{ expr }` embed in a view block.
    fn parse_view_embed(&mut self) -> ViewEmbed {
        let open = self.expect(TokenKind::LBrace, "expected `{` for view embed");
        let start = open.span.start.0;
        let expr = self.parse_expr();
        let close = self.expect(TokenKind::RBrace, "expected `}` to close view embed");
        let end = close.span.end.0;
        ViewEmbed {
            id: self.id(),
            span: Span::new(self.file, start, end),
            expr,
        }
    }

    fn parse_generic_params(&mut self) -> Vec<GenericParam> {
        if self.take_if(TokenKind::Less).is_none() {
            return Vec::new();
        }
        let mut params = Vec::new();
        self.skip_newlines();
        while !self.at_greater() && !self.at(TokenKind::Eof) {
            let name = self.parse_name("expected generic parameter name");
            let mut bounds = Vec::new();
            if self.take_if(TokenKind::Colon).is_some() {
                bounds.push(self.parse_path_or_error("expected generic bound"));
                while self.take_if(TokenKind::Plus).is_some() {
                    bounds.push(self.parse_path_or_error("expected generic bound"));
                }
            } else {
                // Keep the original Phase-02 token production compatible for
                // an unambiguous `T + Bound` spelling, while the normative
                // documented form is `T: Bound`.
                while self.take_if(TokenKind::Plus).is_some() {
                    bounds.push(self.parse_path_or_error("expected generic bound"));
                }
            }
            params.push(GenericParam { name, bounds });
            if self.take_if(TokenKind::Comma).is_none() {
                break;
            }
            self.skip_newlines();
        }
        self.expect_greater("expected `>` after generic parameters");
        params
    }

    fn parse_where_clause(&mut self) -> Vec<WherePredicate> {
        if self.take_if(TokenKind::Where).is_none() {
            return Vec::new();
        }
        let mut predicates = Vec::new();
        loop {
            let ty = self.parse_type_or_error("expected type in where predicate");
            self.expect(TokenKind::Colon, "expected `:` in where predicate");
            let mut bounds = Vec::new();
            bounds.push(self.parse_path_or_error("expected where bound"));
            while self.take_if(TokenKind::Plus).is_some() {
                bounds.push(self.parse_path_or_error("expected where bound"));
            }
            predicates.push(WherePredicate { ty, bounds });
            if self.take_if(TokenKind::Comma).is_none() {
                break;
            }
        }
        predicates
    }

    fn parse_type_or_error(&mut self, message: &str) -> Type {
        if self.can_start_type() {
            self.parse_type()
        } else {
            self.error_here("E0002", message);
            self.recovered = true;
            self.error_type_at_current()
        }
    }

    fn parse_type(&mut self) -> Type {
        let start = self.current_span().start.0;
        let kind = if self.take_if(TokenKind::Bang).is_some() {
            TypeKind::Never
        } else if self.at(TokenKind::Fn) {
            self.bump();
            self.expect(TokenKind::LParen, "expected `(` in function type");
            let mut params = Vec::new();
            while !self.at(TokenKind::RParen) && !self.at(TokenKind::Eof) {
                params.push(self.parse_type_or_error("expected function parameter type"));
                if self.take_if(TokenKind::Comma).is_none() {
                    break;
                }
            }
            self.expect(TokenKind::RParen, "expected `)` in function type");
            self.expect(TokenKind::Arrow, "expected `->` in function type");
            let return_type = Box::new(self.parse_type_or_error("expected function result type"));
            TypeKind::Function {
                params,
                return_type,
            }
        } else if self.at_name("borrow") || self.at(TokenKind::Mut) {
            let mode = if self.at_name("borrow") {
                self.bump();
                ParamMode::Borrow
            } else {
                self.bump();
                ParamMode::Mut
            };
            let inner = Box::new(self.parse_type_or_error("expected referenced type"));
            TypeKind::Reference { mode, inner }
        } else if self.at(TokenKind::Star) {
            self.bump();
            let mutable = if self.take_if(TokenKind::Mut).is_some() {
                true
            } else if self.take_if(TokenKind::Const).is_some() {
                false
            } else {
                self.error_here("E0002", "expected `const` or `mut` after `*`");
                false
            };
            let inner = Box::new(self.parse_type_or_error("expected pointed-to type"));
            TypeKind::Pointer { mutable, inner }
        } else if self.take_if(TokenKind::LParen).is_some() {
            self.skip_newlines();
            if self.take_if(TokenKind::RParen).is_some() {
                TypeKind::Tuple(Vec::new())
            } else {
                let first = self.parse_type_or_error("expected tuple type");
                if self.take_if(TokenKind::Comma).is_some() {
                    let mut types = vec![first];
                    while !self.at(TokenKind::RParen) && !self.at(TokenKind::Eof) {
                        types.push(self.parse_type_or_error("expected tuple element type"));
                        if self.take_if(TokenKind::Comma).is_none() {
                            break;
                        }
                    }
                    self.expect(TokenKind::RParen, "expected `)` after tuple type");
                    TypeKind::Tuple(types)
                } else {
                    self.expect(TokenKind::RParen, "expected `)` after type");
                    first.kind
                }
            }
        } else if self.take_if(TokenKind::LBracket).is_some() {
            let element = Box::new(self.parse_type_or_error("expected array element type"));
            if self.take_if(TokenKind::Semi).is_some() {
                let length = self.parse_const_expr();
                self.expect(TokenKind::RBracket, "expected `]` after array type");
                TypeKind::Array {
                    element,
                    length: Box::new(length),
                }
            } else {
                self.expect(TokenKind::RBracket, "expected `]` after slice type");
                TypeKind::Slice(element)
            }
        } else {
            TypeKind::Path(self.parse_type_path_or_error("expected a type"))
        };
        let end = self.previous_end(start);
        Type {
            span: Span::new(self.file, start, end),
            kind,
        }
    }

    fn parse_const_expr(&mut self) -> Expr {
        let expression = self.parse_expr();
        if !is_const_expression(&expression) {
            self.error_at(
                expression.span,
                "E0002",
                "constant expressions allow only literals, paths, parentheses, and integer arithmetic",
            );
        }
        expression
    }

    fn parse_block(&mut self) -> Block {
        let start_token = self.expect(TokenKind::LBrace, "expected `{`");
        let start = start_token.span.start.0;
        let mut statements = Vec::new();
        let mut tail = None;
        self.skip_newlines();
        while !self.at(TokenKind::RBrace) && !self.at(TokenKind::Eof) {
            let before = self.position;
            if self.at(TokenKind::Let) {
                let statement = self.parse_let_statement();
                statements.push(statement);
                self.require_statement_separator();
            } else if self.at(TokenKind::Const) {
                let start_stmt = self.current_span().start.0;
                let declaration = self.parse_const_decl();
                if self.surface.pro() && declaration.ty.is_none() {
                    self.error_at(
                        Span::point(self.file, start_stmt),
                        "E0002",
                        "Pro local constants require an explicit type",
                    );
                }
                let end_stmt = self.previous_end(start_stmt);
                statements.push(Stmt {
                    id: self.id(),
                    span: Span::new(self.file, start_stmt, end_stmt),
                    kind: StmtKind::Const(declaration),
                });
                self.require_statement_separator();
            } else if self.at(TokenKind::Defer) {
                let start_stmt = self.bump().span.start.0;
                let expression = self.parse_expr();
                let end_stmt = expression.span.end.0;
                statements.push(Stmt {
                    id: self.id(),
                    span: Span::new(self.file, start_stmt, end_stmt),
                    kind: StmtKind::Defer(expression),
                });
                self.require_statement_separator();
            } else {
                let expression = self.parse_expr();
                if self.take_if(TokenKind::Semi).is_some() {
                    let span = expression.span;
                    statements.push(Stmt {
                        id: self.id(),
                        span,
                        kind: StmtKind::Expr {
                            expr: expression,
                            has_semicolon: true,
                        },
                    });
                    self.skip_newlines();
                } else if self.at(TokenKind::RBrace) {
                    tail = Some(Box::new(expression));
                    break;
                } else if self.at(TokenKind::Newline) {
                    self.consume_newlines();
                    if self.at(TokenKind::RBrace) {
                        tail = Some(Box::new(expression));
                        break;
                    }
                    if self.surface.pro() {
                        self.error_at(expression.span, "E0002", "Pro expression statements require `;` unless they are the final tail expression");
                    }
                    let span = expression.span;
                    statements.push(Stmt {
                        id: self.id(),
                        span,
                        kind: StmtKind::Expr {
                            expr: expression,
                            has_semicolon: false,
                        },
                    });
                } else if self.surface.compact()
                    && is_braced_expression(&expression)
                    && self.can_start_expression()
                {
                    // Phase-02 positive fixtures use the expression-oriented
                    // Compact shorthand `while { ... } value` on one line.
                    // A closed control-flow block is unambiguous here, so it
                    // acts as the omitted statement boundary; normal binary,
                    // call, and field continuations are still handled by the
                    // Pratt/postfix parser before this branch.
                    let span = expression.span;
                    statements.push(Stmt {
                        id: self.id(),
                        span,
                        kind: StmtKind::Expr {
                            expr: expression,
                            has_semicolon: false,
                        },
                    });
                } else {
                    self.error_at(
                        expression.span,
                        "E0002",
                        "expected `;`, newline, or `}` after expression",
                    );
                    let span = expression.span;
                    statements.push(Stmt {
                        id: self.id(),
                        span,
                        kind: StmtKind::Expr {
                            expr: expression,
                            has_semicolon: false,
                        },
                    });
                    self.recover_statement();
                }
            }
            if self.position == before {
                self.bump();
                self.recovered = true;
            }
            self.skip_newlines();
        }
        let close = self.expect(TokenKind::RBrace, "expected `}` to close block");
        Block {
            id: self.id(),
            span: Span::new(self.file, start, close.span.end.0),
            statements,
            tail,
        }
    }

    fn parse_let_statement(&mut self) -> Stmt {
        let start = self.bump().span.start.0;
        let mutable = self.take_if(TokenKind::Mut).is_some();
        let pattern = self.parse_pattern();
        let ty = if self.take_if(TokenKind::Colon).is_some() {
            Some(self.parse_type_or_error("expected local type"))
        } else {
            if self.surface.pro() {
                self.error_here("E0002", "Pro local bindings require an explicit type");
            }
            None
        };
        self.expect(TokenKind::Eq, "expected `=` in let binding");
        let initializer = self.parse_expr();
        let end = initializer.span.end.0;
        Stmt {
            id: self.id(),
            span: Span::new(self.file, start, end),
            kind: StmtKind::Let {
                mutable,
                pattern,
                ty,
                initializer,
            },
        }
    }

    fn require_statement_separator(&mut self) {
        if self.take_if(TokenKind::Semi).is_some() {
            self.skip_newlines();
            return;
        }
        if self.at(TokenKind::Newline) {
            if self.surface.pro() {
                self.error_here("E0002", "Pro statements require `;`");
            }
            self.consume_newlines();
            return;
        }
        if self.at(TokenKind::RBrace) {
            self.error_here("E0002", "expected `;` after statement");
            return;
        }
        self.error_here("E0002", "expected `;` or newline after statement");
        self.recover_statement();
    }

    fn parse_pattern(&mut self) -> Pattern {
        let first = self.parse_pattern_atom();
        if !self.at(TokenKind::Pipe) {
            return first;
        }
        let start = first.span.start.0;
        let mut patterns = vec![first];
        while self.take_if(TokenKind::Pipe).is_some() {
            patterns.push(self.parse_pattern_atom());
        }
        let end = patterns
            .last()
            .map_or(self.current_span().start.0, |pattern| pattern.span.end.0);
        Pattern {
            span: Span::new(self.file, start, end),
            kind: PatternKind::Or(patterns),
        }
    }

    fn parse_pattern_atom(&mut self) -> Pattern {
        let start = self.current_span().start.0;
        if self.at_name("_") {
            let token = self.bump();
            return Pattern {
                span: token.span,
                kind: PatternKind::Wildcard,
            };
        }
        let mutable = self.take_if(TokenKind::Mut).is_some();
        if mutable && !self.is_name_like() {
            self.error_here("E0002", "expected binding name after `mut`");
            return Pattern {
                span: Span::new(self.file, start, self.current_span().start.0),
                kind: PatternKind::Error,
            };
        }
        if self.is_literal_token() {
            let literal = self.parse_literal();
            return Pattern {
                span: Span::new(self.file, start, self.previous_end(start)),
                kind: PatternKind::Literal(literal),
            };
        }
        if self.take_if(TokenKind::LParen).is_some() {
            let mut patterns = Vec::new();
            self.skip_newlines();
            while !self.at(TokenKind::RParen) && !self.at(TokenKind::Eof) {
                patterns.push(self.parse_pattern());
                if self.take_if(TokenKind::Comma).is_none() {
                    break;
                }
                self.skip_newlines();
            }
            let close = self.expect(TokenKind::RParen, "expected `)` after tuple pattern");
            return Pattern {
                span: Span::new(self.file, start, close.span.end.0),
                kind: PatternKind::Tuple(patterns),
            };
        }
        let path = self.parse_path_or_error("expected a pattern");
        if self.take_if(TokenKind::LBrace).is_some() {
            let mut fields = Vec::new();
            self.skip_newlines();
            while !self.at(TokenKind::RBrace) && !self.at(TokenKind::Eof) {
                let name = self.parse_name("expected struct pattern field");
                let pattern = if self.take_if(TokenKind::Colon).is_some() {
                    Some(self.parse_pattern())
                } else {
                    if self.surface.pro() {
                        self.error_here(
                            "E0002",
                            "Pro struct patterns require explicit field patterns",
                        );
                    }
                    None
                };
                fields.push(PatternField { name, pattern });
                if self.take_if(TokenKind::Comma).is_none() {
                    break;
                }
                self.skip_newlines();
            }
            let close = self.expect(TokenKind::RBrace, "expected `}` after struct pattern");
            return Pattern {
                span: Span::new(self.file, start, close.span.end.0),
                kind: PatternKind::Struct { path, fields },
            };
        }
        if self.take_if(TokenKind::LParen).is_some() {
            let mut payload = Vec::new();
            self.skip_newlines();
            while !self.at(TokenKind::RParen) && !self.at(TokenKind::Eof) {
                payload.push(self.parse_pattern());
                if self.take_if(TokenKind::Comma).is_none() {
                    break;
                }
                self.skip_newlines();
            }
            let close = self.expect(TokenKind::RParen, "expected `)` after enum pattern");
            return Pattern {
                span: Span::new(self.file, start, close.span.end.0),
                kind: PatternKind::Path { path, payload },
            };
        }
        let simple_name = path.segments.len() == 1 && path.generic_args.is_empty();
        let is_binding = simple_name
            && path
                .segments
                .first()
                .is_some_and(|name| name.chars().next().is_some_and(char::is_lowercase));
        if mutable || is_binding {
            Pattern {
                span: path.span,
                kind: PatternKind::Binding {
                    name: path.segments.first().cloned().unwrap_or_default(),
                    mutable,
                },
            }
        } else {
            Pattern {
                span: path.span,
                kind: PatternKind::Path {
                    path,
                    payload: Vec::new(),
                },
            }
        }
    }

    fn parse_expr(&mut self) -> Expr {
        self.parse_assignment()
    }

    fn parse_assignment(&mut self) -> Expr {
        let left = self.parse_range();
        let Some(op) = self.parse_assign_op() else {
            return left;
        };
        let right = self.parse_assignment();
        let span = left.span.join(right.span).unwrap_or(left.span);
        Expr {
            id: self.id(),
            span,
            kind: ExprKind::Assign {
                op,
                target: Box::new(left),
                value: Box::new(right),
            },
        }
    }

    fn parse_range(&mut self) -> Expr {
        let left = self.parse_binary(1);
        if self.at(TokenKind::DotDot) || self.at(TokenKind::DotDotEq) {
            let inclusive = self.bump().kind == TokenKind::DotDotEq;
            let right = self.parse_binary(1);
            let span = left.span.join(right.span).unwrap_or(left.span);
            if self.at(TokenKind::DotDot) || self.at(TokenKind::DotDotEq) {
                self.error_here("E0002", "range operators are non-associative");
            }
            return Expr {
                id: self.id(),
                span,
                kind: ExprKind::Range {
                    inclusive,
                    start: Box::new(left),
                    end: Box::new(right),
                },
            };
        }
        left
    }

    fn parse_binary(&mut self, min_precedence: u8) -> Expr {
        let mut left = self.parse_unary();
        while let Some((operator, precedence)) = binary_operator(self.current_kind()) {
            if precedence < min_precedence {
                break;
            }
            self.bump();
            let right = self.parse_binary(precedence + 1);
            let span = left.span.join(right.span).unwrap_or(left.span);
            if precedence == 3
                && matches!(
                    left.kind,
                    ExprKind::Binary {
                        op: BinaryOp::Eq
                            | BinaryOp::NotEq
                            | BinaryOp::Less
                            | BinaryOp::LessEq
                            | BinaryOp::Greater
                            | BinaryOp::GreaterEq,
                        ..
                    }
                )
            {
                self.error_at(span, "E0002", "comparison operators are non-associative");
            }
            left = Expr {
                id: self.id(),
                span,
                kind: ExprKind::Binary {
                    op: operator,
                    left: Box::new(left),
                    right: Box::new(right),
                },
            };
        }
        left
    }

    fn parse_unary(&mut self) -> Expr {
        let op = match self.current_kind() {
            TokenKind::Bang => Some(UnaryOp::Not),
            TokenKind::Minus => Some(UnaryOp::Neg),
            TokenKind::Plus => Some(UnaryOp::Plus),
            TokenKind::Tilde => Some(UnaryOp::BitNot),
            TokenKind::Star => Some(UnaryOp::Deref),
            _ => None,
        };
        if let Some(op) = op {
            let start = self.bump().span.start.0;
            let expression = self.parse_unary();
            let span = Span::new(self.file, start, expression.span.end.0);
            Expr {
                id: self.id(),
                span,
                kind: ExprKind::Unary {
                    op,
                    expr: Box::new(expression),
                },
            }
        } else if self.at(TokenKind::Amp) {
            // Address-of: `&place` -> `*const T`, `&mut place` -> `*mut T`.
            let start = self.bump().span.start.0;
            let op = if self.take_if(TokenKind::Mut).is_some() {
                UnaryOp::AddrOfMut
            } else {
                UnaryOp::AddrOf
            };
            let expression = self.parse_unary();
            let span = Span::new(self.file, start, expression.span.end.0);
            Expr {
                id: self.id(),
                span,
                kind: ExprKind::Unary {
                    op,
                    expr: Box::new(expression),
                },
            }
        } else {
            self.parse_postfix()
        }
    }

    fn parse_postfix(&mut self) -> Expr {
        let mut expression = self.parse_primary();
        loop {
            match self.current_kind() {
                TokenKind::LParen => {
                    self.bump();
                    let mut args = Vec::new();
                    self.skip_newlines();
                    while !self.at(TokenKind::RParen) && !self.at(TokenKind::Eof) {
                        args.push(self.parse_expr());
                        if self.take_if(TokenKind::Comma).is_none() {
                            break;
                        }
                        self.skip_newlines();
                    }
                    let close = self.expect(TokenKind::RParen, "expected `)` after call arguments");
                    let span = Span::new(self.file, expression.span.start.0, close.span.end.0);
                    expression = Expr {
                        id: self.id(),
                        span,
                        kind: ExprKind::Call {
                            callee: Box::new(expression),
                            args,
                        },
                    };
                }
                TokenKind::LBracket => {
                    self.bump();
                    let index = self.parse_expr();
                    let close =
                        self.expect(TokenKind::RBracket, "expected `]` after index expression");
                    let span = Span::new(self.file, expression.span.start.0, close.span.end.0);
                    expression = Expr {
                        id: self.id(),
                        span,
                        kind: ExprKind::Index {
                            target: Box::new(expression),
                            index: Box::new(index),
                        },
                    };
                }
                TokenKind::Dot => {
                    self.bump();
                    if self.take_if(TokenKind::Await).is_some() {
                        let span = Span::new(
                            self.file,
                            expression.span.start.0,
                            self.previous_end(expression.span.start.0),
                        );
                        expression = Expr {
                            id: self.id(),
                            span,
                            kind: ExprKind::Await(Box::new(expression)),
                        };
                    } else {
                        let field = self.parse_name_or_integer("expected field name after `.`");
                        let span = Span::new(
                            self.file,
                            expression.span.start.0,
                            self.previous_end(expression.span.start.0),
                        );
                        expression = Expr {
                            id: self.id(),
                            span,
                            kind: ExprKind::Field {
                                target: Box::new(expression),
                                field,
                            },
                        };
                    }
                }
                TokenKind::Question => {
                    let end = self.bump().span.end.0;
                    expression = Expr {
                        id: self.id(),
                        span: Span::new(self.file, expression.span.start.0, end),
                        kind: ExprKind::Try(Box::new(expression)),
                    };
                }
                TokenKind::As => {
                    self.bump();
                    let ty = self.parse_type_or_error("expected cast type after `as`");
                    let span = Span::new(self.file, expression.span.start.0, ty.span.end.0);
                    expression = Expr {
                        id: self.id(),
                        span,
                        kind: ExprKind::Cast {
                            expr: Box::new(expression),
                            ty: Box::new(ty),
                        },
                    };
                }
                _ => break,
            }
        }
        expression
    }

    fn parse_expr_before_block(&mut self) -> Expr {
        let previous = self.suppress_struct_literals;
        self.suppress_struct_literals = true;
        let expression = self.parse_expr();
        self.suppress_struct_literals = previous;
        expression
    }

    fn parse_primary(&mut self) -> Expr {
        let token = self.current().clone();
        match token.kind {
            TokenKind::Int
            | TokenKind::Float
            | TokenKind::Char
            | TokenKind::String
            | TokenKind::Bytes
            | TokenKind::True
            | TokenKind::False => {
                let literal = self.parse_literal();
                Expr {
                    id: self.id(),
                    span: token.span,
                    kind: ExprKind::Literal(literal),
                }
            }
            TokenKind::LParen => self.parse_tuple_or_group_expr(),
            TokenKind::LBracket => self.parse_array_expr(),
            TokenKind::LBrace => {
                let block = self.parse_block();
                let span = block.span;
                Expr {
                    id: self.id(),
                    span,
                    kind: ExprKind::Block(block),
                }
            }
            TokenKind::If => self.parse_if_expr(),
            TokenKind::Match => self.parse_match_expr(),
            TokenKind::While => self.parse_while_expr(),
            TokenKind::Loop => self.parse_loop_expr(),
            TokenKind::For => self.parse_for_expr(),
            TokenKind::Return | TokenKind::Ret => self.parse_return_expr(),
            TokenKind::Break => self.parse_break_expr(),
            TokenKind::Continue => {
                let token = self.bump();
                Expr {
                    id: self.id(),
                    span: token.span,
                    kind: ExprKind::Continue,
                }
            }
            TokenKind::Pipe => self.parse_closure(false),
            TokenKind::Move => {
                self.bump();
                if self.at(TokenKind::Pipe) {
                    let mut closure = self.parse_closure(true);
                    closure.span = Span::new(self.file, token.span.start.0, closure.span.end.0);
                    closure
                } else {
                    self.error_at(
                        token.span,
                        "E0002",
                        "`move` in an expression must introduce a closure",
                    );
                    self.error_expr_at(token.span)
                }
            }
            TokenKind::Async => {
                let start = self.bump().span.start.0;
                let is_move = self.take_if(TokenKind::Move).is_some();
                let block = self.parse_block();
                let span = Span::new(self.file, start, block.span.end.0);
                Expr {
                    id: self.id(),
                    span,
                    kind: ExprKind::Async { is_move, block },
                }
            }
            TokenKind::Unsafe => {
                let start = self.bump().span.start.0;
                let block = self.parse_block();
                let span = Span::new(self.file, start, block.span.end.0);
                Expr {
                    id: self.id(),
                    span,
                    kind: ExprKind::Unsafe(block),
                }
            }
            TokenKind::Identifier | TokenKind::SelfKw | TokenKind::SelfType => {
                let path = self.parse_path_or_error("expected expression path");
                if self.at(TokenKind::LBrace) && !self.suppress_struct_literals {
                    self.parse_struct_expr(path)
                } else {
                    let span = path.span;
                    Expr {
                        id: self.id(),
                        span,
                        kind: ExprKind::Path(path),
                    }
                }
            }
            TokenKind::Error => {
                self.bump();
                self.recovered = true;
                self.error_expr_at(token.span)
            }
            _ => {
                self.error_here("E0002", "expected expression");
                self.recovered = true;
                if !self.at(TokenKind::Eof) {
                    self.bump();
                }
                self.error_expr_at(token.span)
            }
        }
    }

    fn parse_tuple_or_group_expr(&mut self) -> Expr {
        let start = self.bump().span.start.0;
        self.skip_newlines();
        if let Some(close) = self.take_if(TokenKind::RParen) {
            return Expr {
                id: self.id(),
                span: Span::new(self.file, start, close.span.end.0),
                kind: ExprKind::Tuple(Vec::new()),
            };
        }
        let first = self.parse_expr();
        if self.take_if(TokenKind::Comma).is_none() {
            let close = self.expect(TokenKind::RParen, "expected `)` after expression");
            let mut grouped = first;
            grouped.span = Span::new(self.file, start, close.span.end.0);
            return grouped;
        }
        let mut expressions = vec![first];
        self.skip_newlines();
        while !self.at(TokenKind::RParen) && !self.at(TokenKind::Eof) {
            expressions.push(self.parse_expr());
            if self.take_if(TokenKind::Comma).is_none() {
                break;
            }
            self.skip_newlines();
        }
        let close = self.expect(TokenKind::RParen, "expected `)` after tuple expression");
        Expr {
            id: self.id(),
            span: Span::new(self.file, start, close.span.end.0),
            kind: ExprKind::Tuple(expressions),
        }
    }

    fn parse_array_expr(&mut self) -> Expr {
        let start = self.bump().span.start.0;
        let mut expressions = Vec::new();
        self.skip_newlines();
        while !self.at(TokenKind::RBracket) && !self.at(TokenKind::Eof) {
            expressions.push(self.parse_expr());
            if self.take_if(TokenKind::Comma).is_none() {
                break;
            }
            self.skip_newlines();
        }
        let close = self.expect(TokenKind::RBracket, "expected `]` after array expression");
        Expr {
            id: self.id(),
            span: Span::new(self.file, start, close.span.end.0),
            kind: ExprKind::Array(expressions),
        }
    }

    fn parse_struct_expr(&mut self, path: Path) -> Expr {
        let start = path.span.start.0;
        self.expect(TokenKind::LBrace, "expected `{` in struct expression");
        let mut fields = Vec::new();
        self.skip_newlines();
        while !self.at(TokenKind::RBrace) && !self.at(TokenKind::Eof) {
            let field_start = self.current_span().start.0;
            let name = self.parse_name("expected struct field name");
            let field_name_span = Span::new(self.file, field_start, self.previous_end(field_start));
            let shorthand = self.take_if(TokenKind::Colon).is_none();
            if shorthand && self.surface.pro() {
                self.error_here("E0002", "Pro struct literals require explicit field values");
            }
            let value = if shorthand {
                let span = field_name_span;
                Expr {
                    id: self.id(),
                    span,
                    kind: ExprKind::Path(Path {
                        span,
                        absolute: false,
                        segments: vec![name.clone()],
                        generic_args: Vec::new(),
                        turbofish: false,
                    }),
                }
            } else {
                self.parse_expr()
            };
            fields.push(StructExprField {
                name,
                value,
                shorthand,
            });
            if self.take_if(TokenKind::Comma).is_none() {
                break;
            }
            self.skip_newlines();
        }
        let close = self.expect(TokenKind::RBrace, "expected `}` after struct expression");
        Expr {
            id: self.id(),
            span: Span::new(self.file, start, close.span.end.0),
            kind: ExprKind::Struct { path, fields },
        }
    }

    fn parse_if_expr(&mut self) -> Expr {
        let start = self.bump().span.start.0;
        let condition = self.parse_expr_before_block();
        let then_branch = self.parse_block();
        let else_branch = if self.take_if(TokenKind::Else).is_some() {
            if self.at(TokenKind::If) {
                Some(ElseBranch::If(Box::new(self.parse_if_expr())))
            } else {
                Some(ElseBranch::Block(self.parse_block()))
            }
        } else {
            None
        };
        let end = match &else_branch {
            Some(ElseBranch::Block(block)) => block.span.end.0,
            Some(ElseBranch::If(expression)) => expression.span.end.0,
            None => then_branch.span.end.0,
        };
        Expr {
            id: self.id(),
            span: Span::new(self.file, start, end),
            kind: ExprKind::If {
                condition: Box::new(condition),
                then_branch,
                else_branch,
            },
        }
    }

    fn parse_match_expr(&mut self) -> Expr {
        let start = self.bump().span.start.0;
        let scrutinee = self.parse_expr_before_block();
        self.expect(TokenKind::LBrace, "expected `{` after match scrutinee");
        let mut arms = Vec::new();
        self.skip_newlines();
        while !self.at(TokenKind::RBrace) && !self.at(TokenKind::Eof) {
            let arm_start = self.current_span().start.0;
            let pattern = self.parse_pattern();
            let guard = if self.take_if(TokenKind::If).is_some() {
                Some(self.parse_expr())
            } else {
                None
            };
            self.expect(TokenKind::FatArrow, "expected `=>` in match arm");
            let body = self.parse_expr();
            let arm_end = body.span.end.0;
            arms.push(MatchArm {
                span: Span::new(self.file, arm_start, arm_end),
                pattern,
                guard,
                body,
            });
            if self.take_if(TokenKind::Comma).is_none() && !self.at(TokenKind::RBrace) {
                self.error_here("E0002", "expected `,` between match arms");
                self.recover_list(TokenKind::RBrace, TokenKind::Comma);
            }
            self.skip_newlines();
        }
        let close = self.expect(TokenKind::RBrace, "expected `}` after match arms");
        Expr {
            id: self.id(),
            span: Span::new(self.file, start, close.span.end.0),
            kind: ExprKind::Match {
                scrutinee: Box::new(scrutinee),
                arms,
            },
        }
    }

    fn parse_while_expr(&mut self) -> Expr {
        let start = self.bump().span.start.0;
        let condition = self.parse_expr_before_block();
        let body = self.parse_block();
        Expr {
            id: self.id(),
            span: Span::new(self.file, start, body.span.end.0),
            kind: ExprKind::While {
                condition: Box::new(condition),
                body,
            },
        }
    }

    fn parse_loop_expr(&mut self) -> Expr {
        let start = self.bump().span.start.0;
        let body = self.parse_block();
        Expr {
            id: self.id(),
            span: Span::new(self.file, start, body.span.end.0),
            kind: ExprKind::Loop { body },
        }
    }

    fn parse_for_expr(&mut self) -> Expr {
        let start = self.bump().span.start.0;
        let pattern = self.parse_pattern();
        self.expect(TokenKind::In, "expected `in` in for expression");
        let iterator = self.parse_expr_before_block();
        let body = self.parse_block();
        Expr {
            id: self.id(),
            span: Span::new(self.file, start, body.span.end.0),
            kind: ExprKind::For {
                pattern,
                iterator: Box::new(iterator),
                body,
            },
        }
    }

    fn parse_return_expr(&mut self) -> Expr {
        let start = self.bump().span.start.0;
        let value = if self.at_expression_boundary() {
            None
        } else {
            Some(Box::new(self.parse_expr()))
        };
        let end = value
            .as_ref()
            .map_or(self.previous_end(start), |expr| expr.span.end.0);
        Expr {
            id: self.id(),
            span: Span::new(self.file, start, end),
            kind: ExprKind::Return(value),
        }
    }

    fn parse_break_expr(&mut self) -> Expr {
        let start = self.bump().span.start.0;
        let value = if self.at_expression_boundary() {
            None
        } else {
            Some(Box::new(self.parse_expr()))
        };
        let end = value
            .as_ref()
            .map_or(self.previous_end(start), |expr| expr.span.end.0);
        Expr {
            id: self.id(),
            span: Span::new(self.file, start, end),
            kind: ExprKind::Break(value),
        }
    }

    fn parse_closure(&mut self, is_move: bool) -> Expr {
        let start = self.current_span().start.0;
        self.expect(TokenKind::Pipe, "expected `|` to start closure");
        let mut params = Vec::new();
        while !self.at(TokenKind::Pipe) && !self.at(TokenKind::Eof) {
            let pattern = self.parse_pattern_atom();
            let ty = if self.take_if(TokenKind::Colon).is_some() {
                Some(self.parse_type_or_error("expected closure parameter type"))
            } else {
                None
            };
            if self.surface.pro() && ty.is_none() {
                self.error_here("E0002", "Pro closure parameters require explicit types");
            }
            params.push(ClosureParam { pattern, ty });
            if self.take_if(TokenKind::Comma).is_none() {
                break;
            }
        }
        self.expect(TokenKind::Pipe, "expected closing `|` in closure");
        let body = if self.at(TokenKind::LBrace) {
            ClosureBody::Block(self.parse_block())
        } else {
            ClosureBody::Expression(Box::new(self.parse_expr()))
        };
        let end = match &body {
            ClosureBody::Block(block) => block.span.end.0,
            ClosureBody::Expression(expr) => expr.span.end.0,
        };
        Expr {
            id: self.id(),
            span: Span::new(self.file, start, end),
            kind: ExprKind::Closure {
                is_move,
                params,
                body,
            },
        }
    }

    fn parse_literal(&mut self) -> Literal {
        let token = self.bump();
        match token.kind {
            TokenKind::True => Literal::Bool(true),
            TokenKind::False => Literal::Bool(false),
            TokenKind::Int => Literal::Int(token.text),
            TokenKind::Float => Literal::Float(token.text),
            TokenKind::Char => Literal::Char(token.text),
            TokenKind::String => Literal::String(token.text),
            TokenKind::Bytes => Literal::Bytes(token.text),
            _ => {
                self.error_at(token.span, "E0002", "expected literal");
                Literal::Int("0".to_string())
            }
        }
    }

    fn parse_path_or_error(&mut self, message: &str) -> Path {
        self.parse_path_or_error_with_angle(message, false)
    }

    fn parse_type_path_or_error(&mut self, message: &str) -> Path {
        self.parse_path_or_error_with_angle(message, true)
    }

    fn parse_path_or_error_with_angle(&mut self, message: &str, allow_angle: bool) -> Path {
        if self.can_start_path() {
            self.parse_path_inner(allow_angle)
        } else {
            self.error_here("E0002", message);
            self.recovered = true;
            Path {
                span: self.current_span(),
                absolute: false,
                segments: vec!["<error>".to_string()],
                generic_args: Vec::new(),
                turbofish: false,
            }
        }
    }

    fn parse_path_inner(&mut self, allow_angle: bool) -> Path {
        let start = self.current_span().start.0;
        let absolute = self.take_if(TokenKind::ColonColon).is_some();
        let mut segments = Vec::new();
        let mut turbofish = false;
        loop {
            if !self.can_start_path_segment() {
                break;
            }
            segments.push(self.bump().text);
            if !self.at(TokenKind::ColonColon) {
                break;
            }
            if self.peek_kind(1, TokenKind::LBrace) {
                // Leave `::` for the grouped-use parser.
                break;
            }
            self.bump();
            if self.at(TokenKind::Less) {
                // `::<...>` is the expression generic-argument spelling.
                turbofish = true;
                break;
            }
        }
        if segments.is_empty() {
            self.error_here("E0002", "expected a path segment after `::`");
            self.recovered = true;
        }
        let mut generic_args = Vec::new();
        if self.at(TokenKind::Less) && (allow_angle || turbofish) {
            self.bump();
            self.skip_newlines();
            while !self.at_greater() && !self.at(TokenKind::Eof) {
                generic_args.push(self.parse_type_or_error("expected generic argument type"));
                if self.take_if(TokenKind::Comma).is_none() {
                    break;
                }
                self.skip_newlines();
            }
            self.expect_greater("expected `>` after generic arguments");
        }
        let end = self.previous_end(start);
        Path {
            span: Span::new(self.file, start, end),
            absolute,
            segments,
            generic_args,
            turbofish,
        }
    }

    fn parse_name(&mut self, message: &str) -> String {
        if self.at(TokenKind::Identifier) {
            self.bump().text
        } else {
            self.error_here("E0002", message);
            self.recovered = true;
            "<error>".to_string()
        }
    }

    fn parse_name_or_integer(&mut self, message: &str) -> String {
        if self.at(TokenKind::Identifier) || self.at(TokenKind::Int) {
            self.bump().text
        } else {
            self.error_here("E0002", message);
            "<error>".to_string()
        }
    }

    fn can_start_type(&self) -> bool {
        matches!(
            self.current_kind(),
            TokenKind::Bang
                | TokenKind::Fn
                | TokenKind::Mut
                | TokenKind::Star
                | TokenKind::LParen
                | TokenKind::LBracket
                | TokenKind::Identifier
                | TokenKind::SelfKw
                | TokenKind::SelfType
        )
    }

    fn can_start_path(&self) -> bool {
        self.at(TokenKind::ColonColon) || self.can_start_path_segment()
    }

    fn can_start_path_segment(&self) -> bool {
        self.is_name_like()
    }

    fn is_name_like(&self) -> bool {
        matches!(
            self.current_kind(),
            TokenKind::Identifier | TokenKind::SelfKw | TokenKind::SelfType
        )
    }

    fn is_literal_token(&self) -> bool {
        matches!(
            self.current_kind(),
            TokenKind::Int
                | TokenKind::Float
                | TokenKind::Char
                | TokenKind::String
                | TokenKind::Bytes
                | TokenKind::True
                | TokenKind::False
        )
    }

    fn parse_assign_op(&mut self) -> Option<AssignOp> {
        let op = match self.current_kind() {
            TokenKind::Eq => AssignOp::Set,
            TokenKind::PlusEq => AssignOp::Add,
            TokenKind::MinusEq => AssignOp::Sub,
            TokenKind::StarEq => AssignOp::Mul,
            TokenKind::SlashEq => AssignOp::Div,
            _ => return None,
        };
        self.bump();
        Some(op)
    }

    fn expect_member_separator(&mut self) {
        if self.take_if(TokenKind::Semi).is_some() {
            return;
        }
        if self.surface.pro() {
            self.error_here("E0002", "Pro member signatures require `;`");
        } else if self.at(TokenKind::Newline) {
            self.bump();
        } else {
            self.error_here("E0002", "expected `;` or newline after member signature");
        }
    }

    fn at_expression_boundary(&self) -> bool {
        matches!(
            self.current_kind(),
            TokenKind::Semi
                | TokenKind::Comma
                | TokenKind::RBrace
                | TokenKind::RParen
                | TokenKind::RBracket
                | TokenKind::Newline
                | TokenKind::Eof
        )
    }

    fn can_start_expression(&self) -> bool {
        matches!(
            self.current_kind(),
            TokenKind::Identifier
                | TokenKind::SelfKw
                | TokenKind::SelfType
                | TokenKind::Int
                | TokenKind::Float
                | TokenKind::Char
                | TokenKind::String
                | TokenKind::Bytes
                | TokenKind::True
                | TokenKind::False
                | TokenKind::LParen
                | TokenKind::LBracket
                | TokenKind::LBrace
                | TokenKind::If
                | TokenKind::Match
                | TokenKind::While
                | TokenKind::Loop
                | TokenKind::For
                | TokenKind::Return
                | TokenKind::Ret
                | TokenKind::Break
                | TokenKind::Continue
                | TokenKind::Pipe
                | TokenKind::Move
                | TokenKind::Async
                | TokenKind::Unsafe
                | TokenKind::Bang
                | TokenKind::Minus
                | TokenKind::Plus
                | TokenKind::Star
                | TokenKind::Tilde
        )
    }

    fn skip_newlines(&mut self) {
        while self.at(TokenKind::Newline) {
            self.bump();
        }
    }

    fn consume_newlines(&mut self) {
        self.skip_newlines();
    }

    fn skip_separators(&mut self) {
        while self.at(TokenKind::Newline) || self.at(TokenKind::Semi) {
            self.bump();
        }
    }

    fn recover_item(&mut self) {
        while !matches!(
            self.current_kind(),
            TokenKind::Eof | TokenKind::Newline | TokenKind::Semi | TokenKind::RBrace
        ) {
            self.bump();
        }
    }

    fn recover_statement(&mut self) {
        while !matches!(
            self.current_kind(),
            TokenKind::Eof | TokenKind::Newline | TokenKind::Semi | TokenKind::RBrace
        ) {
            self.bump();
        }
        self.skip_separators();
    }

    fn recover_list(&mut self, close: TokenKind, separator: TokenKind) {
        while !matches!(self.current_kind(), TokenKind::Eof)
            && !self.at(close)
            && !self.at(separator)
        {
            self.bump();
        }
        self.take_if(separator);
    }

    fn error_type_at_current(&mut self) -> Type {
        let span = self.current_span();
        Type {
            span,
            kind: TypeKind::Error,
        }
    }

    fn error_expr_at(&mut self, span: Span) -> Expr {
        Expr {
            id: self.id(),
            span,
            kind: ExprKind::Error,
        }
    }

    fn error_here(&mut self, code: &str, message: &str) {
        self.error_at(self.current_span(), code, message);
    }

    fn error_at(&mut self, span: Span, code: &str, message: &str) {
        self.diagnostics
            .push(Diagnostic::error(code, Stage::Parse, span, message));
        self.recovered = true;
    }

    fn current(&self) -> &Token {
        self.tokens
            .get(self.position)
            .or_else(|| self.tokens.last())
            .expect("parser always has EOF")
    }

    fn current_kind(&self) -> TokenKind {
        if self.split_greater.is_some() {
            TokenKind::Greater
        } else {
            self.current().kind
        }
    }

    fn current_span(&self) -> Span {
        if let Some(span) = self.split_greater {
            Span::new(self.file, span.start.0.saturating_add(1), span.end.0)
        } else {
            self.current().span
        }
    }

    fn peek_kind(&self, distance: usize, kind: TokenKind) -> bool {
        self.tokens
            .get(self.position + distance)
            .is_some_and(|token| token.kind == kind)
    }

    fn at(&self, kind: TokenKind) -> bool {
        self.current_kind() == kind
    }

    fn at_name(&self, name: &str) -> bool {
        self.current().is_name(name)
    }

    fn bump(&mut self) -> Token {
        if let Some(span) = self.split_greater.take() {
            return Token::new(
                TokenKind::Greater,
                Span::new(self.file, span.start.0.saturating_add(1), span.end.0),
                ">",
            );
        }
        let token = self.current().clone();
        if !self.at(TokenKind::Eof) {
            self.position = self.position.saturating_add(1);
        }
        token
    }

    fn take_if(&mut self, kind: TokenKind) -> Option<Token> {
        if self.at(kind) {
            Some(self.bump())
        } else {
            None
        }
    }

    fn expect(&mut self, kind: TokenKind, message: &str) -> Token {
        if self.at(kind) {
            self.bump()
        } else {
            self.error_here("E0002", message);
            Token::new(TokenKind::Error, self.current_span(), "")
        }
    }

    fn at_greater(&self) -> bool {
        self.current_kind() == TokenKind::Greater || self.current().kind == TokenKind::Shr
    }

    fn expect_greater(&mut self, message: &str) -> Token {
        if self.current().kind == TokenKind::Shr && self.split_greater.is_none() {
            let token = self.bump();
            self.split_greater = Some(token.span);
            return Token::new(
                TokenKind::Greater,
                Span::new(self.file, token.span.start.0, token.span.start.0 + 1),
                ">",
            );
        }
        self.expect(TokenKind::Greater, message)
    }

    fn bump_text_if(&mut self, kind: TokenKind) -> Option<String> {
        self.take_if(kind).map(|token| token.text)
    }

    fn previous_end(&self, fallback: u32) -> u32 {
        if self.split_greater.is_some() {
            return self.current_span().start.0;
        }
        if self.position == 0 {
            fallback
        } else {
            self.tokens
                .get(self.position.saturating_sub(1))
                .map_or(fallback, |token| token.span.end.0)
        }
    }

    fn id(&mut self) -> NodeId {
        let id = NodeId(self.next_id);
        self.next_id = self.next_id.saturating_add(1);
        id
    }
}

fn is_const_expression(expression: &Expr) -> bool {
    match &expression.kind {
        ExprKind::Literal(_) | ExprKind::Path(_) => true,
        ExprKind::Unary {
            op: UnaryOp::Plus | UnaryOp::Neg,
            expr,
        } => is_const_expression(expr),
        ExprKind::Binary {
            op: BinaryOp::Add | BinaryOp::Sub | BinaryOp::Mul,
            left,
            right,
        } => is_const_expression(left) && is_const_expression(right),
        _ => false,
    }
}

fn is_braced_expression(expression: &Expr) -> bool {
    matches!(
        expression.kind,
        ExprKind::Block(_)
            | ExprKind::If { .. }
            | ExprKind::Match { .. }
            | ExprKind::While { .. }
            | ExprKind::Loop { .. }
            | ExprKind::For { .. }
            | ExprKind::Async { .. }
            | ExprKind::Unsafe(_)
    )
}

fn binary_operator(kind: TokenKind) -> Option<(BinaryOp, u8)> {
    Some(match kind {
        TokenKind::OrOr => (BinaryOp::Or, 1),
        TokenKind::AndAnd => (BinaryOp::And, 2),
        TokenKind::EqEq => (BinaryOp::Eq, 3),
        TokenKind::NotEq => (BinaryOp::NotEq, 3),
        TokenKind::Less => (BinaryOp::Less, 3),
        TokenKind::LessEq => (BinaryOp::LessEq, 3),
        TokenKind::Greater => (BinaryOp::Greater, 3),
        TokenKind::GreaterEq => (BinaryOp::GreaterEq, 3),
        TokenKind::Pipe => (BinaryOp::BitOr, 4),
        TokenKind::Caret => (BinaryOp::BitXor, 5),
        TokenKind::Amp => (BinaryOp::BitAnd, 6),
        TokenKind::Shl => (BinaryOp::Shl, 7),
        TokenKind::Shr => (BinaryOp::Shr, 7),
        TokenKind::Plus => (BinaryOp::Add, 8),
        TokenKind::Minus => (BinaryOp::Sub, 8),
        TokenKind::Star => (BinaryOp::Mul, 9),
        TokenKind::Slash => (BinaryOp::Div, 9),
        TokenKind::Percent => (BinaryOp::Rem, 9),
        _ => return None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use nexa_ast::{BinaryOp, ExprKind, ItemKind, Surface, TraitItem, TypeKind};
    use nexa_source::FileId;

    fn parsed(source: &str, surface: Surface) -> Parsed {
        parse(FileId(0), source, surface)
    }

    #[test]
    fn compact_precedence_and_expression_body() {
        let result = parsed("fn add(a: I32, b: I32) = a + b * 2", Surface::Compact);
        assert!(
            !result.diagnostics.has_errors(),
            "{:?}",
            result.diagnostics.as_slice()
        );
        let ItemKind::Function(function) = &result.program.items[0].kind else {
            panic!("function")
        };
        let FunctionBody::Expression(expression) = function.body.as_ref().expect("body") else {
            panic!("expression body")
        };
        assert!(matches!(
            expression.kind,
            ExprKind::Binary {
                op: BinaryOp::Add,
                ..
            }
        ));
    }

    #[test]
    fn pro_requires_explicit_bindings_but_accepts_tail_expression() {
        let result = parsed("fn main() -> I32 { let x: I32 = 1; x }", Surface::Pro);
        assert!(
            !result.diagnostics.has_errors(),
            "{:?}",
            result.diagnostics.as_slice()
        );
        let ItemKind::Function(function) = &result.program.items[0].kind else {
            panic!("function")
        };
        let FunctionBody::Block(block) = function.body.as_ref().expect("body") else {
            panic!("block")
        };
        assert_eq!(block.statements.len(), 1);
        assert!(block.tail.is_some());
    }

    #[test]
    fn parses_declarations_control_flow_generics_and_patterns() {
        let source = "struct Point { x: I32, y: I32 }\nenum Maybe<T> { Empty, Full(T) }\nfn f<T: Copy>(value: Maybe<T>) -> I32 { match value { Maybe::Empty => 0, Maybe::Full(_) => 1, } }";
        let result = parsed(source, Surface::Pro);
        assert!(
            !result.diagnostics.has_errors(),
            "{:?}",
            result.diagnostics.as_slice()
        );
        assert_eq!(result.program.items.len(), 3);
        assert!(matches!(result.program.items[0].kind, ItemKind::Struct(_)));
        assert!(matches!(result.program.items[1].kind, ItemKind::Enum(_)));
        assert!(matches!(
            result.program.items[2].kind,
            ItemKind::Function(_)
        ));
    }

    #[test]
    fn malformed_input_recovers_and_reports_multiple_errors() {
        let result = parsed("fn broken( { let x = ; struct {", Surface::Compact);
        assert!(result.program.recovered);
        assert!(result.diagnostics.len() >= 2);
        assert!(
            result.program.items.iter().any(|item| match &item.kind {
                ItemKind::Function(function) => function.body.is_none(),
                ItemKind::Error => true,
                _ => false,
            }) || result.program.recovered
        );
    }

    #[test]
    fn nested_generic_closers_are_split_in_parser_context() {
        let result = parsed(
            "fn f(x: Option<Vec<I32>>) -> Option<Vec<I32>> { x }",
            Surface::Pro,
        );
        assert!(
            !result.diagnostics.has_errors(),
            "{:?}",
            result.diagnostics.as_slice()
        );
        let ItemKind::Function(function) = &result.program.items[0].kind else {
            panic!("function")
        };
        assert!(matches!(function.params[0].ty.kind, TypeKind::Path(_)));
    }

    #[test]
    fn compact_newline_statements_do_not_merge() {
        let result = parsed("fn f() { let x = 1\nlet y = 2\nx + y }", Surface::Compact);
        assert!(
            !result.diagnostics.has_errors(),
            "{:?}",
            result.diagnostics.as_slice()
        );
        let ItemKind::Function(function) = &result.program.items[0].kind else {
            panic!("function")
        };
        let FunctionBody::Block(block) = function.body.as_ref().expect("body") else {
            panic!("body")
        };
        assert_eq!(block.statements.len(), 2);
        assert!(block.tail.is_some());
    }

    #[test]
    fn pro_rejects_compact_only_forms_and_keeps_explicit_const_signatures() {
        for source in [
            "fn f() { 1 }",
            "fn f() -> I32 = 1",
            "struct Point { x: I32 }\nfn f(x: I32) -> Point { Point { x } }",
            "struct Point { x: I32 }\nfn f(p: Point) -> I32 { let Point { x } = p; x }",
            "trait T { fn f() -> I32\n}",
        ] {
            let result = parsed(source, Surface::Pro);
            assert!(
                result.diagnostics.has_errors(),
                "accepted Compact-only Pro source: {source:?}"
            );
        }

        let result = parsed(
            "trait Show { const TAG: I32; fn show(borrow self) -> I32; }\nfn f() -> I32 { const X: I32 = 1; X }",
            Surface::Pro,
        );
        assert!(
            !result.diagnostics.has_errors(),
            "{:?}",
            result.diagnostics.as_slice()
        );
        let ItemKind::Trait(trait_decl) = &result.program.items[0].kind else {
            panic!("trait")
        };
        let TraitItem::Const(constant) = &trait_decl.items[0] else {
            panic!("associated constant")
        };
        assert!(constant.value.is_none());
    }

    #[test]
    fn nested_generic_closer_spans_include_their_own_delimiter() {
        let source = "fn f(x: Option<Vec<I32>>) -> Option<Vec<I32>> { x }";
        let result = parsed(source, Surface::Pro);
        assert!(
            !result.diagnostics.has_errors(),
            "{:?}",
            result.diagnostics.as_slice()
        );
        let ItemKind::Function(function) = &result.program.items[0].kind else {
            panic!("function")
        };
        let TypeKind::Path(outer) = &function.params[0].ty.kind else {
            panic!("outer path")
        };
        let TypeKind::Path(inner) = &outer.generic_args[0].kind else {
            panic!("inner path")
        };
        assert_eq!(&source[outer.span.range()], "Option<Vec<I32>>");
        assert_eq!(&source[inner.span.range()], "Vec<I32>");
    }

    // =================================================================
    // UI component parser tests (Phase 09 — 9A.1.1)
    // =================================================================

    /// Simple component with state and view (exercises §10 V-11 Counter shape).
    #[test]
    fn ui_parse_simple_component_with_state() {
        let source = r#"component Counter(start: I32) {
    state count = start
    view {
        Text(text: count.get())
    }
}"#;
        let result = parsed(source, Surface::Compact);
        assert!(
            !result.diagnostics.has_errors(),
            "diagnostics: {:?}",
            result.diagnostics.as_slice()
        );
        let ItemKind::Component(comp) = &result.program.items[0].kind else {
            panic!("expected component");
        };
        assert_eq!(comp.name, "Counter");
        assert_eq!(comp.properties.len(), 1);
        assert_eq!(comp.properties[0].name, "start");
        assert_eq!(comp.properties[0].mode, PropMode::Borrow);
        let ComponentBody::Full(ref body) = comp.body else {
            panic!("expected full body");
        };
        assert_eq!(body.members.len(), 1);
        let ComponentMember::State(ref state) = body.members[0] else {
            panic!("expected state member");
        };
        assert_eq!(state.name, "count");
        assert!(state.ty.is_none());
        assert_eq!(body.view.entries.len(), 1);
    }

    /// Component with borrow and take properties, hooks, and conditional view
    /// (exercises §10 V-08 Status shape — Pro form).
    #[test]
    fn ui_parse_component_with_hooks_pro() {
        let source = r#"component Status(borrow label: str) {
    state load: I32 = 0;
    on mount { load.set(1); }
    on unmount { log("done"); }
    view {
        Text(text: label);
        if load.get() == 0 {
            Text(text: "idle");
        } else {
            Text(text: "loading");
        };
    }
}"#;
        let result = parsed(source, Surface::Pro);
        assert!(
            !result.diagnostics.has_errors(),
            "diagnostics: {:?}",
            result.diagnostics.as_slice()
        );
        let ItemKind::Component(comp) = &result.program.items[0].kind else {
            panic!("expected component");
        };
        assert_eq!(comp.name, "Status");
        assert_eq!(comp.properties.len(), 1);
        assert_eq!(comp.properties[0].mode, PropMode::Borrow);
        assert_eq!(comp.properties[0].name, "label");
        let ComponentBody::Full(ref body) = comp.body else {
            panic!("expected full body");
        };
        // state + on mount + on unmount = 3 members
        assert_eq!(body.members.len(), 3);
        assert!(matches!(body.members[0], ComponentMember::State(_)));
        assert!(matches!(body.members[1], ComponentMember::Hook(_)));
        assert!(matches!(body.members[2], ComponentMember::Hook(_)));
        // view has 2 entries: Text + if
        assert_eq!(body.view.entries.len(), 2);
    }

    /// Component with element properties, children blocks, and for loop
    /// (exercises §10 V-05 Accordion shape — keyed for in view).
    #[test]
    fn ui_parse_component_with_for_and_element_children() {
        let source = r#"component Accordion(take items: Vec<String>) {
    state open: Bool = false
    view {
        Column(gap: 4.0) {
            for item in items.iter() key item {
                Text(text: item)
            }
        }
    }
}"#;
        let result = parsed(source, Surface::Compact);
        assert!(
            !result.diagnostics.has_errors(),
            "diagnostics: {:?}",
            result.diagnostics.as_slice()
        );
        let ItemKind::Component(comp) = &result.program.items[0].kind else {
            panic!("expected component");
        };
        assert_eq!(comp.name, "Accordion");
        assert_eq!(comp.properties.len(), 1);
        assert_eq!(comp.properties[0].mode, PropMode::Take);
        assert_eq!(comp.properties[0].name, "items");
        let ComponentBody::Full(ref body) = comp.body else {
            panic!("expected full body");
        };
        // View has one entry: Column element
        assert_eq!(body.view.entries.len(), 1);
        let ViewEntry::Node(ViewNode::Element(ref col)) = body.view.entries[0] else {
            panic!("expected Column element");
        };
        assert_eq!(col.path.display_name(), "Column");
        assert_eq!(col.properties.len(), 1);
        assert_eq!(col.properties[0].name, "gap");
        assert!(!col.properties[0].shorthand);
        // Column has one child: for loop
        assert!(col.children.is_some());
        let children = col.children.as_ref().unwrap();
        assert_eq!(children.entries.len(), 1);
        let ViewEntry::Node(ViewNode::For(ref vf)) = children.entries[0] else {
            panic!("expected for loop");
        };
        assert!(vf.key.is_some());
        assert_eq!(vf.body.entries.len(), 1);
    }

    /// Component with match in view (exercises §10 V-03 TodoList shape).
    #[test]
    fn ui_parse_component_with_match_view() {
        let source = r#"component Viewer(take value: String) {
    state n: I32 = 0
    view {
        match n {
            0 => Text(text: "zero"),
            _ => Text(text: "other"),
        }
    }
}"#;
        let result = parsed(source, Surface::Compact);
        assert!(
            !result.diagnostics.has_errors(),
            "diagnostics: {:?}",
            result.diagnostics.as_slice()
        );
        let ItemKind::Component(comp) = &result.program.items[0].kind else {
            panic!("expected component");
        };
        let ComponentBody::Full(ref body) = comp.body else {
            panic!("expected full body");
        };
        assert_eq!(body.view.entries.len(), 1);
        let ViewEntry::Node(ViewNode::Match(ref vm)) = body.view.entries[0] else {
            panic!("expected match");
        };
        assert_eq!(vm.arms.len(), 2);
    }

    /// AST structure assertion: verify the exact structure of a parsed component.
    /// Note: uses closure param `|e|` (no type annotation needed) since the fix.
    #[test]
    fn ui_ast_structure_assertion() {
        let source = r#"component Toggle(label: borrow str) {
    state open: Bool = false
    view {
        Button(label: label, on_click: move |e| open.set(!open.get()))
    }
}"#;
        let result = parsed(source, Surface::Compact);
        assert!(
            !result.diagnostics.has_errors(),
            "diagnostics: {:?}",
            result.diagnostics.as_slice()
        );
        let ItemKind::Component(comp) = &result.program.items[0].kind else {
            panic!("expected component");
        };
        // Component name
        assert_eq!(comp.name, "Toggle");
        assert!(comp.generics.is_empty());
        // Property: label: borrow str
        assert_eq!(comp.properties.len(), 1);
        assert_eq!(comp.properties[0].name, "label");
        assert_eq!(comp.properties[0].mode, PropMode::Borrow);
        // Body
        let ComponentBody::Full(ref body) = comp.body else {
            panic!("expected full body");
        };
        // One member: state open: Bool = false
        assert_eq!(body.members.len(), 1);
        let ComponentMember::State(ref state) = body.members[0] else {
            panic!("expected state");
        };
        assert_eq!(state.name, "open");
        assert!(state.ty.is_some());
        // View has one entry: Button element
        assert_eq!(body.view.entries.len(), 1);
        let ViewEntry::Node(ViewNode::Element(ref btn)) = body.view.entries[0] else {
            panic!("expected Button element");
        };
        assert_eq!(btn.path.display_name(), "Button");
        assert_eq!(btn.properties.len(), 2);
        assert_eq!(btn.properties[0].name, "label");
        assert!(!btn.properties[0].shorthand);
        assert_eq!(btn.properties[1].name, "on_click");
        assert!(!btn.properties[1].shorthand);
        assert!(btn.children.is_none());
    }

    /// Source span assertion: verify exact byte-offset spans for a component.
    #[test]
    fn ui_source_span_assertion() {
        let source = "component A(x: I32) {\n    state n = x\n    view {\n        Text(text: n)\n    }\n}";
        let result = parsed(source, Surface::Compact);
        assert!(
            !result.diagnostics.has_errors(),
            "diagnostics: {:?}",
            result.diagnostics.as_slice()
        );
        let ItemKind::Component(comp) = &result.program.items[0].kind else {
            panic!("expected component");
        };
        let ComponentBody::Full(ref body) = comp.body else {
            panic!("expected full body");
        };
        // The component spans the entire source.
        assert_eq!(comp.name, "A");
        // The state declaration span.
        let ComponentMember::State(ref state) = body.members[0] else {
            panic!("expected state");
        };
        // State "state n = x" starts at byte 24 (after "component A(x: I32) {\n    ")
        // and ends after "x" at byte 35.
        assert_eq!(
            &source[state.span.range()],
            "state n = x",
            "state span mismatch: got {:?}",
            state.span
        );
        // The view block spans from the first `{` of view to the closing `}`.
        let view_span_str = &source[body.view.span.range()];
        assert!(
            view_span_str.starts_with('{') && view_span_str.ends_with('}'),
            "view block span should be brace-delimited, got: {view_span_str:?}"
        );
    }

    /// View embed: `{ expr }` in a view block.
    #[test]
    fn ui_parse_view_embed() {
        let source = r#"component A(take children: Vec<I32>) {
    state n: I32 = 0
    view {
        Column {
            { n.get() }
        }
    }
}"#;
        let result = parsed(source, Surface::Compact);
        assert!(
            !result.diagnostics.has_errors(),
            "diagnostics: {:?}",
            result.diagnostics.as_slice()
        );
        let ItemKind::Component(comp) = &result.program.items[0].kind else {
            panic!("expected component");
        };
        let ComponentBody::Full(ref body) = comp.body else {
            panic!("expected full body");
        };
        let ViewEntry::Node(ViewNode::Element(ref col)) = body.view.entries[0] else {
            panic!("expected Column element");
        };
        let children = col.children.as_ref().unwrap();
        assert_eq!(children.entries.len(), 1);
        let ViewEntry::Node(ViewNode::Embed(_)) = children.entries[0] else {
            panic!("expected embed");
        };
    }

    /// If-else in view block.
    #[test]
    fn ui_parse_view_if_else() {
        let source = r#"component A() {
    state flag: Bool = true
    view {
        if flag.get() {
            Text(text: "yes")
        } else {
            Text(text: "no")
        }
    }
}"#;
        let result = parsed(source, Surface::Compact);
        assert!(
            !result.diagnostics.has_errors(),
            "diagnostics: {:?}",
            result.diagnostics.as_slice()
        );
        let ItemKind::Component(comp) = &result.program.items[0].kind else {
            panic!("expected component");
        };
        let ComponentBody::Full(ref body) = comp.body else {
            panic!("expected full body");
        };
        let ViewEntry::Node(ViewNode::If(ref vi)) = body.view.entries[0] else {
            panic!("expected if");
        };
        assert!(vi.else_branch.is_some());
    }

    // ---- Invalid examples (§11) — rejection tests ----

    /// X-17: `mut` property mode is rejected with E1013.
    #[test]
    fn ui_reject_mut_property_mode() {
        let source = r#"component A(mut n: I32) {
    state x: I32 = 0
    view {
        Text(text: n)
    }
}"#;
        let result = parsed(source, Surface::Compact);
        assert!(
            result.diagnostics.has_errors(),
            "expected error for mut property mode"
        );
        let diags = result.diagnostics.as_slice();
        assert!(
            diags.iter().any(|d| d.code == "E1013"),
            "expected E1013 diagnostic, got: {:?}",
            diags
        );
    }

    /// X-21 (second case): component body without `view` is rejected with E0002.
    #[test]
    fn ui_reject_missing_view() {
        let source = r#"component B() {
    state n = 0
}"#;
        let result = parsed(source, Surface::Compact);
        assert!(
            result.diagnostics.has_errors(),
            "expected error for missing view"
        );
        let diags = result.diagnostics.as_slice();
        assert!(
            diags.iter().any(|d| d.code == "E0002"),
            "expected E0002 diagnostic, got: {:?}",
            diags
        );
    }

    /// Component with a state declaration inside a view block (X-06 shape).
    /// State in view context should be treated as an unknown view node and
    /// rejected at the view-entry level. The view block still parses but
    /// with a recovery error.
    #[test]
    fn ui_reject_state_in_view_block() {
        let source = r#"component A(flag: Bool) {
    state n: I32 = 0
    view {
        if flag {
            state m = 0
        }
    }
}"#;
        let result = parsed(source, Surface::Compact);
        // The parser should report an error because `state` is not a valid
        // view entry (it's not let, if, for, match, embed, or element).
        assert!(
            result.diagnostics.has_errors(),
            "expected error for state inside view block"
        );
    }

    /// Component with let binding in view block (valid).
    #[test]
    fn ui_parse_let_in_view_block() {
        let source = r#"component A() {
    state n: I32 = 0
    view {
        let x = n.get()
        Text(text: x)
    }
}"#;
        let result = parsed(source, Surface::Compact);
        assert!(
            !result.diagnostics.has_errors(),
            "diagnostics: {:?}",
            result.diagnostics.as_slice()
        );
        let ItemKind::Component(comp) = &result.program.items[0].kind else {
            panic!("expected component");
        };
        let ComponentBody::Full(ref body) = comp.body else {
            panic!("expected full body");
        };
        assert_eq!(body.view.entries.len(), 2);
        assert!(matches!(body.view.entries[0], ViewEntry::Let(_)));
        assert!(matches!(
            body.view.entries[1],
            ViewEntry::Node(ViewNode::Element(_))
        ));
    }

    /// Component with generic parameters.
    #[test]
    fn ui_parse_generic_component() {
        let source = r#"component Chooser<T: Clone>(options: borrow Vec<T>) {
    state selected: Bool = false
    view {
        Text(text: "hi")
    }
}"#;
        let result = parsed(source, Surface::Compact);
        assert!(
            !result.diagnostics.has_errors(),
            "diagnostics: {:?}",
            result.diagnostics.as_slice()
        );
        let ItemKind::Component(comp) = &result.program.items[0].kind else {
            panic!("expected component");
        };
        assert_eq!(comp.name, "Chooser");
        assert_eq!(comp.generics.len(), 1);
        assert_eq!(comp.generics[0].name, "T");
    }

    /// Existing tests still pass — component is a contextual keyword so
    /// identifiers named "component" remain valid in non-item position.
    #[test]
    fn ui_component_keyword_is_contextual() {
        // `component` as a variable name should still parse.
        let source = "fn f() -> I32 { let component = 1\ncomponent }";
        let result = parsed(source, Surface::Compact);
        assert!(
            !result.diagnostics.has_errors(),
            "diagnostics: {:?}",
            result.diagnostics.as_slice()
        );
    }
}


#[cfg(test)]
mod closure_bug_repro {
    use super::*;
    use nexa_ast::Surface;
    use nexa_source::FileId;

    #[test]
    fn test_pipe_underscore_pipe_closure() {
        let source = "fn f() -> I32 { let g = |_| 42\ng }";
        let result = parse(FileId(0), source, Surface::Compact);
        assert!(
            !result.diagnostics.has_errors(),
            "Should parse |_| closure without errors. Got: {:?}",
            result.diagnostics.as_slice()
        );
    }

    #[test]
    fn test_pipe_x_pipe_closure() {
        let source = "fn f() -> I32 { let g = |x| x + 1\ng(5) }";
        let result = parse(FileId(0), source, Surface::Compact);
        assert!(
            !result.diagnostics.has_errors(),
            "Should parse |x| closure without errors. Got: {:?}",
            result.diagnostics.as_slice()
        );
    }

    #[test]
    fn test_zero_param_closure() {
        let source = "fn f() -> I32 { let g = | | 42\ng() }";
        let result = parse(FileId(0), source, Surface::Compact);
        assert!(!result.diagnostics.has_errors());
    }

    #[test]
    fn test_multi_param_closure() {
        let source = "fn f() -> I32 { let g = |x, y| x + y\ng(1, 2) }";
        let result = parse(FileId(0), source, Surface::Compact);
        assert!(!result.diagnostics.has_errors());
    }

    #[test]
    fn test_typed_closure() {
        let source = "fn f() -> I32 { let g = |x: I32| x + 1\ng(5) }";
        let result = parse(FileId(0), source, Surface::Compact);
        assert!(!result.diagnostics.has_errors());
    }

    #[test]
    fn test_move_closure() {
        let source = "fn f() -> I32 { let v = 1\nlet g = move | | v\ng() }";
        let result = parse(FileId(0), source, Surface::Compact);
        assert!(!result.diagnostics.has_errors());
    }

    #[test]
    fn test_closure_with_block() {
        let source = "fn f() -> I32 { let g = |x| { let y = x + 1\ny * 2 }\ng(5) }";
        let result = parse(FileId(0), source, Surface::Compact);
        assert!(!result.diagnostics.has_errors());
    }
}
