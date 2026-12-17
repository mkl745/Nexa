//! Canonical syntax printer for the frontend AST.
//!
//! This printer intentionally prints from the surface-neutral AST, not by text
//! substitution. It is a conservative formatter: expressions are parenthesized
//! where needed, Compact/Pro declaration requirements are materialized, and a
//! recovered AST is rejected rather than formatted as if it were valid code.

use nexa_ast::*;

/// Formats a valid AST using the requested surface.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum FormatError {
    /// The AST contains a recovery node and cannot be safely formatted.
    RecoveredTree,
}

/// Returns canonical source text.
pub fn format_program(program: &Program, surface: Surface) -> Result<String, FormatError> {
    if program.recovered || contains_error(program) {
        return Err(FormatError::RecoveredTree);
    }
    let mut formatter = Formatter {
        output: String::new(),
        indent: 0,
        surface,
    };
    for (index, item) in program.items.iter().enumerate() {
        if index != 0 {
            formatter.output.push('\n');
        }
        formatter.item(item);
    }
    if !formatter.output.is_empty() {
        formatter.output.push('\n');
    }
    Ok(formatter.output)
}

fn contains_error(program: &Program) -> bool {
    program.items.iter().any(Item::is_error)
}

struct Formatter {
    output: String,
    indent: usize,
    surface: Surface,
}

impl Formatter {
    fn line_start(&mut self) {
        for _ in 0..self.indent {
            self.output.push_str("    ");
        }
    }

    fn item(&mut self, item: &Item) {
        self.attributes(&item.attributes);
        if item.visibility == Visibility::Public {
            self.line_start();
            self.output.push_str("pub ");
        } else {
            self.line_start();
        }
        match &item.kind {
            ItemKind::Function(function) => self.function(function),
            ItemKind::Struct(declaration) => self.struct_decl(declaration),
            ItemKind::Enum(declaration) => self.enum_decl(declaration),
            ItemKind::Trait(declaration) => self.trait_decl(declaration),
            ItemKind::Impl(declaration) => self.impl_decl(declaration),
            ItemKind::TypeAlias(alias) => {
                self.output.push_str("type ");
                self.output.push_str(&alias.name);
                self.generics(&alias.generics);
                self.where_clause(&alias.where_clause);
                self.output.push_str(" = ");
                self.ty(&alias.target);
                self.output.push(';');
            }
            ItemKind::Const(constant) => self.const_decl(constant, true),
            ItemKind::Module(module) => self.module(module),
            ItemKind::Use(use_decl) => self.use_decl(use_decl),
            ItemKind::Extern(extern_block) => self.extern_block(extern_block),
            ItemKind::Component(component) => self.component_decl(component),
            ItemKind::Error => self.output.push_str("/* recovered item */"),
        }
    }

    fn member_prefix(&mut self, attributes: &[Attribute], visibility: Visibility) {
        self.attributes(attributes);
        self.line_start();
        if visibility == Visibility::Public {
            self.output.push_str("pub ");
        }
    }

    fn member_function(&mut self, function: &Function) {
        self.member_prefix(&function.attributes, function.visibility);
        self.function(function);
    }

    fn member_const(&mut self, constant: &ConstDecl) {
        self.member_prefix(&constant.attributes, constant.visibility);
        self.const_decl(constant, true);
    }

    fn function(&mut self, function: &Function) {
        if function.is_async {
            self.output.push_str("async ");
        }
        self.output.push_str("fn ");
        self.output.push_str(&function.name);
        self.generics(&function.generics);
        self.output.push('(');
        for (index, parameter) in function.params.iter().enumerate() {
            if index != 0 {
                self.output.push_str(", ");
            }
            self.param(parameter);
        }
        self.output.push(')');
        if self.surface.pro() || function.return_type.is_some() {
            self.output.push_str(" -> ");
            if let Some(ty) = &function.return_type {
                self.ty(ty);
            } else {
                self.output.push_str("()");
            }
        }
        self.where_clause(&function.where_clause);
        match &function.body {
            Some(FunctionBody::Expression(expression)) if self.surface.compact() => {
                self.output.push_str(" = ");
                self.expr(expression, 0);
            }
            Some(FunctionBody::Expression(expression)) => {
                self.output.push_str(" {");
                self.output.push('\n');
                self.indent += 1;
                self.line_start();
                self.expr(expression, 0);
                self.output.push('\n');
                self.indent -= 1;
                self.line_start();
                self.output.push('}');
            }
            Some(FunctionBody::Block(block)) => self.block(block),
            None => self.output.push(';'),
        }
    }

    fn param(&mut self, parameter: &Param) {
        if parameter.receiver {
            self.mode(parameter.mode);
            self.output.push_str("self");
        } else {
            if self.surface.pro() || parameter.mode != ParamMode::Borrow {
                self.mode(parameter.mode);
            }
            self.pattern(&parameter.pattern);
            self.output.push_str(": ");
            self.ty(&parameter.ty);
        }
    }

    fn mode(&mut self, mode: ParamMode) {
        self.output.push_str(match mode {
            ParamMode::Borrow => "borrow ",
            ParamMode::Mut => "mut ",
            ParamMode::Take => "take ",
        });
    }

    fn struct_decl(&mut self, declaration: &StructDecl) {
        self.output.push_str("struct ");
        self.output.push_str(&declaration.name);
        self.generics(&declaration.generics);
        self.where_clause(&declaration.where_clause);
        self.output.push_str(" {");
        if declaration.fields.is_empty() {
            self.output.push('}');
            return;
        }
        self.output.push('\n');
        self.indent += 1;
        for field in &declaration.fields {
            self.line_start();
            self.field(field);
            self.output.push_str(",\n");
        }
        self.indent -= 1;
        self.line_start();
        self.output.push('}');
    }

    fn enum_decl(&mut self, declaration: &EnumDecl) {
        self.output.push_str("enum ");
        self.output.push_str(&declaration.name);
        self.generics(&declaration.generics);
        self.where_clause(&declaration.where_clause);
        self.output.push_str(" {");
        if declaration.variants.is_empty() {
            self.output.push('}');
            return;
        }
        self.output.push('\n');
        self.indent += 1;
        for variant in &declaration.variants {
            self.line_start();
            self.output.push_str(&variant.name);
            if !variant.tuple_fields.is_empty() {
                self.output.push('(');
                for (index, ty) in variant.tuple_fields.iter().enumerate() {
                    if index != 0 {
                        self.output.push_str(", ");
                    }
                    self.ty(ty);
                }
                self.output.push(')');
            } else if !variant.record_fields.is_empty() {
                self.output.push_str(" { ");
                for (index, field) in variant.record_fields.iter().enumerate() {
                    if index != 0 {
                        self.output.push_str(", ");
                    }
                    self.field(field);
                }
                self.output.push_str(" }");
            }
            self.output.push_str(",\n");
        }
        self.indent -= 1;
        self.line_start();
        self.output.push('}');
    }

    fn trait_decl(&mut self, declaration: &TraitDecl) {
        self.output.push_str("trait ");
        self.output.push_str(&declaration.name);
        self.generics(&declaration.generics);
        self.where_clause(&declaration.where_clause);
        self.output.push_str(" {");
        if declaration.items.is_empty() {
            self.output.push('}');
            return;
        }
        self.output.push('\n');
        self.indent += 1;
        for item in &declaration.items {
            match item {
                TraitItem::Function(function) => self.member_function(function),
                TraitItem::Const(constant) => self.member_const(constant),
                TraitItem::Error => {
                    self.line_start();
                    self.output.push_str("/* recovered member */;");
                }
            }
            self.output.push('\n');
        }
        self.indent -= 1;
        self.line_start();
        self.output.push('}');
    }

    fn impl_decl(&mut self, declaration: &ImplDecl) {
        self.output.push_str("impl");
        self.generics(&declaration.generics);
        self.output.push(' ');
        if let Some(trait_type) = &declaration.trait_type {
            self.ty(trait_type);
            self.output.push_str(" for ");
        }
        self.ty(&declaration.self_type);
        self.where_clause(&declaration.where_clause);
        self.output.push_str(" {");
        if declaration.items.is_empty() {
            self.output.push('}');
            return;
        }
        self.output.push('\n');
        self.indent += 1;
        for item in &declaration.items {
            match item {
                ImplItem::Function(function) => self.member_function(function),
                ImplItem::Const(constant) => self.member_const(constant),
                ImplItem::Error => {
                    self.line_start();
                    self.output.push_str("/* recovered member */");
                }
            }
            self.output.push('\n');
        }
        self.indent -= 1;
        self.line_start();
        self.output.push('}');
    }

    fn const_decl(&mut self, constant: &ConstDecl, terminated: bool) {
        self.output.push_str("const ");
        self.output.push_str(&constant.name);
        if let Some(ty) = &constant.ty {
            self.output.push_str(": ");
            self.ty(ty);
        }
        if let Some(value) = &constant.value {
            self.output.push_str(" = ");
            self.expr(value, 0);
        }
        if terminated {
            self.output.push(';');
        }
    }

    fn module(&mut self, module: &ModuleDecl) {
        self.output.push_str("mod ");
        self.output.push_str(&module.name);
        match &module.body {
            None => self.output.push(';'),
            Some(items) => {
                self.output.push_str(" {");
                if !items.is_empty() {
                    self.output.push('\n');
                    self.indent += 1;
                    for (index, item) in items.iter().enumerate() {
                        if index != 0 {
                            self.output.push('\n');
                        }
                        self.item(item);
                    }
                    self.indent -= 1;
                    self.output.push('\n');
                    self.line_start();
                }
                self.output.push('}');
            }
        }
    }

    fn use_decl(&mut self, declaration: &UseDecl) {
        self.output.push_str("use ");
        self.path(&declaration.path);
        if let Some(alias) = &declaration.alias {
            self.output.push_str(" as ");
            self.output.push_str(alias);
        }
        if !declaration.group.is_empty() {
            self.output.push_str("::{");
            for (index, name) in declaration.group.iter().enumerate() {
                if index != 0 {
                    self.output.push_str(", ");
                }
                self.output.push_str(&name.name);
                if let Some(alias) = &name.alias {
                    self.output.push_str(" as ");
                    self.output.push_str(alias);
                }
            }
            self.output.push('}');
        }
        self.output.push(';');
    }

    fn extern_block(&mut self, block: &ExternBlock) {
        self.output.push_str("extern ");
        self.output.push_str(&block.abi);
        self.output.push_str(" {");
        for function in &block.functions {
            self.output.push('\n');
            self.indent += 1;
            self.line_start();
            if function.visibility == Visibility::Public {
                self.output.push_str("pub ");
            }
            self.output.push_str("fn ");
            self.output.push_str(&function.name);
            self.output.push('(');
            for (index, parameter) in function.params.iter().enumerate() {
                if index != 0 {
                    self.output.push_str(", ");
                }
                self.output.push_str(&parameter.name);
                self.output.push_str(": ");
                self.ty(&parameter.ty);
            }
            self.output.push_str(") -> ");
            self.ty(&function.return_type);
            self.output.push(';');
            self.indent -= 1;
        }
        if !block.functions.is_empty() {
            self.output.push('\n');
            self.line_start();
        }
        self.output.push('}');
    }

    fn component_decl(&mut self, component: &ComponentDecl) {
        self.output.push_str("component ");
        self.output.push_str(&component.name);
        if !component.generics.is_empty() {
            self.generics(&component.generics);
        }
        self.output.push('(');
        for (index, prop) in component.properties.iter().enumerate() {
            if index != 0 {
                self.output.push_str(", ");
            }
            match prop.mode {
                PropMode::Borrow => self.output.push_str("borrow "),
                PropMode::Take => self.output.push_str("take "),
            }
            self.output.push_str(&prop.name);
            self.output.push_str(": ");
            self.ty(&prop.ty);
        }
        self.output.push(')');
        if !component.where_clause.is_empty() {
            self.output.push(' ');
            self.where_clause(&component.where_clause);
        }
        match &component.body {
            ComponentBody::Full(body) => {
                self.output.push_str(" { ");
                for member in &body.members {
                    match member {
                        ComponentMember::State(state) => {
                            self.output.push_str("state ");
                            self.output.push_str(&state.name);
                            if let Some(ref ty) = state.ty {
                                self.output.push_str(": ");
                                self.ty(ty);
                            }
                            self.output.push_str(" = ");
                            self.expr(&state.initializer, 0);
                            self.output.push_str("; ");
                        }
                        ComponentMember::Let(_) => {
                            self.output.push_str("/* let */ ");
                        }
                        ComponentMember::Hook(hook) => {
                            self.output.push_str("on ");
                            let kw = match hook.kind {
                                HookKind::Mount => "mount",
                                HookKind::Update => "update",
                                HookKind::Unmount => "unmount",
                            };
                            self.output.push_str(kw);
                            self.output.push_str(" { /* ... */ } ");
                        }
                    }
                }
                self.output.push_str("view { /* ... */ }");
                self.output.push_str(" }");
            }
            ComponentBody::Short(_node) => {
                self.output.push_str(" = /* view node */");
            }
        }
    }

    fn field(&mut self, field: &Field) {
        if field.visibility == Visibility::Public {
            self.output.push_str("pub ");
        }
        self.output.push_str(&field.name);
        self.output.push_str(": ");
        self.ty(&field.ty);
    }

    fn generics(&mut self, generics: &[GenericParam]) {
        if generics.is_empty() {
            return;
        }
        self.output.push('<');
        for (index, generic) in generics.iter().enumerate() {
            if index != 0 {
                self.output.push_str(", ");
            }
            self.output.push_str(&generic.name);
            for (bound_index, bound) in generic.bounds.iter().enumerate() {
                self.output
                    .push_str(if bound_index == 0 { ": " } else { " + " });
                self.path(bound);
            }
        }
        self.output.push('>');
    }

    fn where_clause(&mut self, predicates: &[WherePredicate]) {
        if predicates.is_empty() {
            return;
        }
        self.output.push_str(" where ");
        for (index, predicate) in predicates.iter().enumerate() {
            if index != 0 {
                self.output.push_str(", ");
            }
            self.ty(&predicate.ty);
            self.output.push_str(": ");
            for (bound_index, bound) in predicate.bounds.iter().enumerate() {
                if bound_index != 0 {
                    self.output.push_str(" + ");
                }
                self.path(bound);
            }
        }
    }

    fn attributes(&mut self, attributes: &[Attribute]) {
        for attribute in attributes {
            self.line_start();
            self.attribute(attribute);
            self.output.push('\n');
        }
    }

    fn attribute(&mut self, attribute: &Attribute) {
        self.output.push_str("#[");
        self.path(&attribute.path);
        if !attribute.arguments.is_empty() {
            self.output.push('(');
            for (index, argument) in attribute.arguments.iter().enumerate() {
                if index != 0 {
                    self.output.push_str(", ");
                }
                self.attribute_argument(argument);
            }
            self.output.push(')');
        }
        self.output.push(']');
    }

    fn attribute_argument(&mut self, argument: &AttributeArgument) {
        self.path(&argument.path);
        if let Some(value) = &argument.value {
            if !matches!(value, AttributeValue::Nested(_)) {
                self.output.push_str(" = ");
            }
            self.attribute_value(value);
        }
    }

    fn attribute_value(&mut self, value: &AttributeValue) {
        match value {
            AttributeValue::Name(name) => self.output.push_str(name),
            AttributeValue::String(value) | AttributeValue::Int(value) => {
                self.output.push_str(value)
            }
            AttributeValue::Bool(value) => {
                self.output.push_str(if *value { "true" } else { "false" })
            }
            AttributeValue::Nested(arguments) => {
                self.output.push('(');
                for (index, argument) in arguments.iter().enumerate() {
                    if index != 0 {
                        self.output.push_str(", ");
                    }
                    self.attribute_argument(argument);
                }
                self.output.push(')');
            }
        }
    }

    fn path(&mut self, path: &Path) {
        if path.absolute {
            self.output.push_str("::");
        }
        self.output.push_str(&path.segments.join("::"));
        if !path.generic_args.is_empty() {
            if path.turbofish {
                self.output.push_str("::<");
            } else {
                self.output.push('<');
            }
            for (index, ty) in path.generic_args.iter().enumerate() {
                if index != 0 {
                    self.output.push_str(", ");
                }
                self.ty(ty);
            }
            self.output.push('>');
        }
    }

    fn ty(&mut self, ty: &Type) {
        match &ty.kind {
            TypeKind::Never => self.output.push('!'),
            TypeKind::Path(path) => self.path(path),
            TypeKind::Reference { mode, inner } => {
                self.mode(*mode);
                self.ty(inner);
            }
            TypeKind::Pointer { mutable, inner } => {
                self.output
                    .push_str(if *mutable { "*mut " } else { "*const " });
                self.ty(inner);
            }
            TypeKind::Function {
                params,
                return_type,
            } => {
                self.output.push_str("fn(");
                for (index, parameter) in params.iter().enumerate() {
                    if index != 0 {
                        self.output.push_str(", ");
                    }
                    self.ty(parameter);
                }
                self.output.push_str(") -> ");
                self.ty(return_type);
            }
            TypeKind::Tuple(types) => {
                self.output.push('(');
                for (index, element) in types.iter().enumerate() {
                    if index != 0 {
                        self.output.push_str(", ");
                    }
                    self.ty(element);
                }
                if types.len() == 1 {
                    self.output.push(',');
                }
                self.output.push(')');
            }
            TypeKind::Array { element, length } => {
                self.output.push('[');
                self.ty(element);
                self.output.push_str("; ");
                self.expr(length, 0);
                self.output.push(']');
            }
            TypeKind::Slice(element) => {
                self.output.push('[');
                self.ty(element);
                self.output.push(']');
            }
            TypeKind::Error => self.output.push_str("<error>"),
        }
    }

    fn pattern(&mut self, pattern: &Pattern) {
        match &pattern.kind {
            PatternKind::Wildcard => self.output.push('_'),
            PatternKind::Binding { name, mutable } => {
                if *mutable {
                    self.output.push_str("mut ");
                }
                self.output.push_str(name);
            }
            PatternKind::Literal(literal) => self.literal(literal),
            PatternKind::Tuple(patterns) => {
                self.output.push('(');
                for (index, p) in patterns.iter().enumerate() {
                    if index != 0 {
                        self.output.push_str(", ");
                    }
                    self.pattern(p);
                }
                self.output.push(')');
            }
            PatternKind::Path { path, payload } => {
                self.path(path);
                if !payload.is_empty() {
                    self.output.push('(');
                    for (index, p) in payload.iter().enumerate() {
                        if index != 0 {
                            self.output.push_str(", ");
                        }
                        self.pattern(p);
                    }
                    self.output.push(')');
                }
            }
            PatternKind::Struct { path, fields } => {
                self.path(path);
                if fields.is_empty() {
                    self.output.push_str(" {}");
                } else {
                    self.output.push_str(" { ");
                    for (index, field) in fields.iter().enumerate() {
                        if index != 0 {
                            self.output.push_str(", ");
                        }
                        self.output.push_str(&field.name);
                        if let Some(pattern) = &field.pattern {
                            self.output.push_str(": ");
                            self.pattern(pattern);
                        } else if self.surface.pro() {
                            self.output.push_str(": ");
                            self.output.push_str(&field.name);
                        }
                    }
                    self.output.push_str(" }");
                }
            }
            PatternKind::Or(patterns) => {
                for (index, p) in patterns.iter().enumerate() {
                    if index != 0 {
                        self.output.push_str(" | ");
                    }
                    self.pattern(p);
                }
            }
            PatternKind::Error => self.output.push_str("<error>"),
        }
    }

    fn block(&mut self, block: &Block) {
        self.output.push_str(" {");
        if block.statements.is_empty() && block.tail.is_none() {
            self.output.push('}');
            return;
        }
        self.output.push('\n');
        self.indent += 1;
        for statement in &block.statements {
            self.line_start();
            self.statement(statement);
            self.output.push('\n');
        }
        if let Some(tail) = &block.tail {
            self.line_start();
            self.expr(tail, 0);
            self.output.push('\n');
        }
        self.indent -= 1;
        self.line_start();
        self.output.push('}');
    }

    fn statement(&mut self, statement: &Stmt) {
        match &statement.kind {
            StmtKind::Let {
                mutable,
                pattern,
                ty,
                initializer,
            } => {
                self.output.push_str("let ");
                if *mutable {
                    self.output.push_str("mut ");
                }
                self.pattern(pattern);
                if let Some(ty) = ty {
                    self.output.push_str(": ");
                    self.ty(ty);
                }
                self.output.push_str(" = ");
                self.expr(initializer, 0);
                self.output.push(';');
            }
            StmtKind::Const(constant) => self.const_decl(constant, true),
            StmtKind::Defer(expression) => {
                self.output.push_str("defer ");
                self.expr(expression, 0);
                self.output.push(';');
            }
            StmtKind::Expr {
                expr,
                has_semicolon,
            } => {
                self.expr(expr, 0);
                if *has_semicolon || self.surface.pro() {
                    self.output.push(';');
                }
            }
            StmtKind::Error => self.output.push_str("/* recovered statement */;"),
        }
    }

    fn expr(&mut self, expression: &Expr, _parent_precedence: u8) {
        match &expression.kind {
            ExprKind::Literal(literal) => self.literal(literal),
            ExprKind::Path(path) => self.path(path),
            ExprKind::Tuple(expressions) => {
                self.output.push('(');
                for (index, expr) in expressions.iter().enumerate() {
                    if index != 0 {
                        self.output.push_str(", ");
                    }
                    self.expr(expr, 0);
                }
                if expressions.len() == 1 {
                    self.output.push(',');
                }
                self.output.push(')');
            }
            ExprKind::Array(expressions) => {
                self.output.push('[');
                for (index, expr) in expressions.iter().enumerate() {
                    if index != 0 {
                        self.output.push_str(", ");
                    }
                    self.expr(expr, 0);
                }
                self.output.push(']');
            }
            ExprKind::Struct { path, fields } => {
                self.path(path);
                if fields.is_empty() {
                    self.output.push_str(" {}");
                } else {
                    self.output.push_str(" { ");
                    for (index, field) in fields.iter().enumerate() {
                        if index != 0 {
                            self.output.push_str(", ");
                        }
                        self.output.push_str(&field.name);
                        if !field.shorthand || self.surface.pro() {
                            self.output.push_str(": ");
                        }
                        self.expr(&field.value, 0);
                    }
                    self.output.push_str(" }");
                }
            }
            ExprKind::Call { callee, args } => {
                self.expr(callee, 10);
                self.output.push('(');
                for (index, arg) in args.iter().enumerate() {
                    if index != 0 {
                        self.output.push_str(", ");
                    }
                    self.expr(arg, 0);
                }
                self.output.push(')');
            }
            ExprKind::Index { target, index } => {
                self.expr(target, 10);
                self.output.push('[');
                self.expr(index, 0);
                self.output.push(']');
            }
            ExprKind::Field { target, field } => {
                self.expr(target, 10);
                self.output.push('.');
                self.output.push_str(field);
            }
            ExprKind::Await(value) => {
                self.expr(value, 10);
                self.output.push_str(".await");
            }
            ExprKind::Try(value) => {
                self.expr(value, 10);
                self.output.push('?');
            }
            ExprKind::Cast { expr, ty } => {
                self.expr(expr, 10);
                self.output.push_str(" as ");
                self.ty(ty);
            }
            ExprKind::Unary { op, expr } => {
                self.output.push_str(match op {
                    UnaryOp::Not => "!",
                    UnaryOp::Neg => "-",
                    UnaryOp::Plus => "+",
                    UnaryOp::BitNot => "~",
                    UnaryOp::Deref => "*",
                    UnaryOp::AddrOf => "&",
                    UnaryOp::AddrOfMut => "&mut ",
                });
                self.expr(expr, 10);
            }
            ExprKind::Binary { op, left, right } => {
                self.output.push('(');
                self.expr(left, 0);
                self.output.push(' ');
                self.output.push_str(binary_text(*op));
                self.output.push(' ');
                self.expr(right, 0);
                self.output.push(')');
            }
            ExprKind::Assign { op, target, value } => {
                self.output.push('(');
                self.expr(target, 0);
                self.output.push(' ');
                self.output.push_str(assign_text(*op));
                self.output.push(' ');
                self.expr(value, 0);
                self.output.push(')');
            }
            ExprKind::Range {
                inclusive,
                start,
                end,
            } => {
                self.expr(start, 0);
                self.output.push_str(if *inclusive { "..=" } else { ".." });
                self.expr(end, 0);
            }
            ExprKind::Block(block) => self.block(block),
            ExprKind::If {
                condition,
                then_branch,
                else_branch,
            } => {
                self.output.push_str("if ");
                self.expr(condition, 0);
                self.block(then_branch);
                if let Some(else_branch) = else_branch {
                    self.output.push_str(" else ");
                    match else_branch {
                        ElseBranch::Block(block) => self.block(block),
                        ElseBranch::If(expression) => self.expr(expression, 0),
                    }
                }
            }
            ExprKind::Match { scrutinee, arms } => {
                self.output.push_str("match ");
                self.expr(scrutinee, 0);
                self.output.push_str(" {");
                for (index, arm) in arms.iter().enumerate() {
                    if index != 0 {
                        self.output.push_str(", ");
                    }
                    self.pattern(&arm.pattern);
                    if let Some(guard) = &arm.guard {
                        self.output.push_str(" if ");
                        self.expr(guard, 0);
                    }
                    self.output.push_str(" => ");
                    self.expr(&arm.body, 0);
                }
                self.output.push('}');
            }
            ExprKind::While { condition, body } => {
                self.output.push_str("while ");
                self.expr(condition, 0);
                self.block(body);
            }
            ExprKind::Loop { body } => {
                self.output.push_str("loop");
                self.block(body);
            }
            ExprKind::For {
                pattern,
                iterator,
                body,
            } => {
                self.output.push_str("for ");
                self.pattern(pattern);
                self.output.push_str(" in ");
                self.expr(iterator, 0);
                self.block(body);
            }
            ExprKind::Return(value) => {
                self.output.push_str("return");
                if let Some(value) = value {
                    self.output.push(' ');
                    self.expr(value, 0);
                }
            }
            ExprKind::Break(value) => {
                self.output.push_str("break");
                if let Some(value) = value {
                    self.output.push(' ');
                    self.expr(value, 0);
                }
            }
            ExprKind::Continue => self.output.push_str("continue"),
            ExprKind::Closure {
                is_move,
                params,
                body,
            } => {
                if *is_move {
                    self.output.push_str("move ");
                }
                self.output.push('|');
                for (index, parameter) in params.iter().enumerate() {
                    if index != 0 {
                        self.output.push_str(", ");
                    }
                    self.pattern(&parameter.pattern);
                    if let Some(ty) = &parameter.ty {
                        self.output.push_str(": ");
                        self.ty(ty);
                    }
                }
                self.output.push('|');
                match body {
                    ClosureBody::Expression(expr) => {
                        self.output.push(' ');
                        self.expr(expr, 0);
                    }
                    ClosureBody::Block(block) => self.block(block),
                }
            }
            ExprKind::Async { is_move, block } => {
                self.output.push_str("async");
                if *is_move {
                    self.output.push_str(" move");
                }
                self.block(block);
            }
            ExprKind::Unsafe(block) => {
                self.output.push_str("unsafe");
                self.block(block);
            }
            ExprKind::Error => self.output.push_str("<error>"),
        }
    }

    fn literal(&mut self, literal: &Literal) {
        match literal {
            Literal::Bool(value) => self.output.push_str(if *value { "true" } else { "false" }),
            Literal::Int(value)
            | Literal::Float(value)
            | Literal::Char(value)
            | Literal::String(value)
            | Literal::Bytes(value) => self.output.push_str(value),
        }
    }
}

fn binary_text(operator: BinaryOp) -> &'static str {
    match operator {
        BinaryOp::Or => "||",
        BinaryOp::And => "&&",
        BinaryOp::Eq => "==",
        BinaryOp::NotEq => "!=",
        BinaryOp::Less => "<",
        BinaryOp::LessEq => "<=",
        BinaryOp::Greater => ">",
        BinaryOp::GreaterEq => ">=",
        BinaryOp::BitOr => "|",
        BinaryOp::BitXor => "^",
        BinaryOp::BitAnd => "&",
        BinaryOp::Shl => "<<",
        BinaryOp::Shr => ">>",
        BinaryOp::Add => "+",
        BinaryOp::Sub => "-",
        BinaryOp::Mul => "*",
        BinaryOp::Div => "/",
        BinaryOp::Rem => "%",
    }
}

fn assign_text(operator: AssignOp) -> &'static str {
    match operator {
        AssignOp::Set => "=",
        AssignOp::Add => "+=",
        AssignOp::Sub => "-=",
        AssignOp::Mul => "*=",
        AssignOp::Div => "/=",
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use nexa_parser::parse;
    use nexa_source::FileId;

    #[test]
    fn formatter_prints_canonical_compact_source() {
        let parsed = parse(
            FileId(0),
            "fn add(a: I32, b: I32) = a+b*2",
            Surface::Compact,
        );
        assert!(
            !parsed.diagnostics.has_errors(),
            "{:?}",
            parsed.diagnostics.as_slice()
        );
        let output = format_program(&parsed.program, Surface::Compact).expect("format");
        assert!(output.contains("fn add"));
        assert!(output.contains("(b * 2)"));
    }

    #[test]
    fn formatter_preserves_expression_turbofish() {
        let parsed = parse(FileId(0), "fn f() = channel::<I32>(4)", Surface::Compact);
        assert!(
            !parsed.diagnostics.has_errors(),
            "{:?}",
            parsed.diagnostics.as_slice()
        );
        let output = format_program(&parsed.program, Surface::Compact).expect("format");
        assert!(output.contains("channel::<I32>(4)"), "{output}");
    }

    #[test]
    fn formatter_materializes_pro_shorthand_and_bound_syntax() {
        let parsed = parse(
            FileId(0),
            "#[cfg(any(unix, target(os = \"x\")))] struct Point<T: Copy + Show> { x: T }\nfn f<T: Copy + Show>(x: T) -> Point<T> = Point { x }",
            Surface::Compact,
        );
        assert!(
            !parsed.diagnostics.has_errors(),
            "{:?}",
            parsed.diagnostics.as_slice()
        );
        let output = format_program(&parsed.program, Surface::Pro).expect("format");
        assert!(output.contains("T: Copy + Show"), "{output}");
        assert!(output.contains("target(os = \"x\")"), "{output}");
        assert!(output.contains("Point { x: x }"), "{output}");
    }

    #[test]
    fn formatter_prints_associated_constant_signatures() {
        let parsed = parse(
            FileId(0),
            "trait T { #[inline] pub fn value(borrow self) -> I32; #[tag] pub const TAG: I32; }",
            Surface::Pro,
        );
        assert!(
            !parsed.diagnostics.has_errors(),
            "{:?}",
            parsed.diagnostics.as_slice()
        );
        let output = format_program(&parsed.program, Surface::Pro).expect("format");
        assert!(output.contains("pub const TAG: I32;"), "{output}");
        assert!(
            output.contains("pub fn value(borrow self) -> I32;"),
            "{output}"
        );
        assert!(output.contains("#[inline]"), "{output}");
        assert!(output.contains("#[tag]"), "{output}");
        assert!(!output.contains(";;"), "{output}");
    }
}
