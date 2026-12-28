//! Pass 1 & 2: symbol collection, collision checks, array resolution, and CONST folding

// Copyright (c) 2025-2026 Jeff Garzik
// SPDX-License-Identifier: MIT

use super::*;

impl Analyzer {
    /// declares it appears textually.
    pub(super) fn collect(&mut self, stmts: &[Stmt], scope: &Scope) {
        for stmt in stmts {
            match &stmt.kind {
                StmtKind::Label(n) => {
                    if self.symbols.lines.insert(*n, scope.clone()).is_some() {
                        self.error(stmt.line, format!("duplicate line number {}", n));
                    }
                }
                StmtKind::LabelName(name) => {
                    if self
                        .symbols
                        .labels
                        .insert(name.clone(), scope.clone())
                        .is_some()
                    {
                        self.error(stmt.line, format!("duplicate label '{}'", name));
                    }
                }
                StmtKind::TypeDef { name, fields } => {
                    let upper = name.to_uppercase();
                    if let Some(prev) = self.symbols.records.get(&upper) {
                        let prev_line = prev.line;
                        self.error_with_note(
                            stmt.line,
                            format!("TYPE '{}' is already defined", name),
                            format!("previous definition is on line {}", prev_line),
                        );
                    }
                    if scope != &Scope::Module {
                        self.error(
                            stmt.line,
                            format!("TYPE '{}' must be defined at module level", name),
                        );
                    }
                    // Lay the record out now. A field whose type is another
                    // record needs that one already defined, which is also what
                    // makes a cycle impossible.
                    let mut info = RecordInfo {
                        line: stmt.line,
                        ..Default::default()
                    };
                    for f in fields {
                        let fu = f.name.to_uppercase();
                        if info.field(&fu).is_some() {
                            self.error(
                                stmt.line,
                                format!("field '{}' is declared twice in TYPE '{}'", f.name, name),
                            );
                            continue;
                        }
                        if let TypeRef::Record(inner) = &f.ty {
                            let iu = inner.to_uppercase();
                            if iu == upper {
                                self.error(
                                    stmt.line,
                                    format!("TYPE '{}' cannot contain itself", name),
                                );
                                continue;
                            }
                            if !self.symbols.records.contains_key(&iu) {
                                self.error(
                                    stmt.line,
                                    format!("field '{}' uses undefined TYPE '{}'", f.name, inner),
                                );
                                continue;
                            }
                        }
                        let words = self.symbols.type_words(&f.ty);
                        info.fields.push((
                            fu,
                            FieldInfo {
                                word: info.words,
                                ty: f.ty.clone(),
                            },
                        ));
                        info.words += words;
                    }
                    self.symbols.records.insert(upper, info);
                }
                StmtKind::OptionBase(n) => {
                    if self.seen_option_base {
                        self.error(stmt.line, "OPTION BASE may appear only once");
                    } else if !self.symbols.arrays.is_empty() {
                        self.error(stmt.line, "OPTION BASE must come before any DIM");
                    }
                    self.seen_option_base = true;
                    self.symbols.option_base = *n;
                }
                StmtKind::Const { name, value } => {
                    let upper = name.to_uppercase();
                    if self.symbols.consts.contains_key(&upper) {
                        self.error(stmt.line, format!("'{}' is already defined", name));
                    }
                    self.fold_overflowed.set(false);
                    match self.const_eval(value) {
                        Some(lit) => {
                            self.symbols.consts.insert(upper, lit);
                        }
                        None if self.fold_overflowed.get() => self.error(
                            stmt.line,
                            format!("Overflow: CONST '{}' does not fit its type", name),
                        ),
                        None => self.error(
                            stmt.line,
                            format!("CONST '{}' must have a constant value", name),
                        ),
                    }
                }
                StmtKind::Shared(items) | StmtKind::Static(items) => {
                    let what = if matches!(stmt.kind, StmtKind::Shared(_)) {
                        "SHARED"
                    } else {
                        "STATIC"
                    };
                    let Scope::Proc(proc) = scope else {
                        self.error(
                            stmt.line,
                            format!("{} belongs inside a SUB or FUNCTION", what),
                        );
                        continue;
                    };
                    let sets = if what == "SHARED" {
                        self.symbols
                            .proc_shared
                            .entry(proc.to_uppercase())
                            .or_default()
                    } else {
                        self.symbols
                            .proc_static
                            .entry(proc.to_uppercase())
                            .or_default()
                    };
                    for item in items {
                        sets.insert(&item.name, item.array);
                    }
                    // A STATIC name with a type is a typed local like DIM AS.
                    if what == "STATIC" {
                        for item in items {
                            if let Some(ty) = &item.ty {
                                if let TypeRef::Record(r) = ty
                                    && !self.symbols.records.contains_key(normalized(r))
                                {
                                    self.error(stmt.line, format!("undefined TYPE '{}'", r));
                                }
                                let map = if item.array {
                                    &mut self.symbols.typed_arrays
                                } else {
                                    &mut self.symbols.typed_vars
                                };
                                map.insert((scope.clone(), item.name.to_uppercase()), ty.clone());
                            }
                        }
                    }
                }
                // REDIM may also introduce an array, so both are collected.
                StmtKind::Dim { decls, .. } | StmtKind::Redim { decls, .. } => {
                    let is_redim = matches!(stmt.kind, StmtKind::Redim { .. });
                    let preserve = matches!(stmt.kind, StmtKind::Redim { preserve: true, .. });
                    if let StmtKind::Dim { shared: true, .. } = &stmt.kind {
                        if scope == &Scope::Module {
                            for decl in decls {
                                self.symbols
                                    .shared_all
                                    .insert(&decl.name, decl.dimensions.is_some());
                            }
                        } else {
                            self.error(
                                stmt.line,
                                "DIM SHARED belongs at module level; inside a procedure, use SHARED",
                            );
                        }
                    }
                    for decl in decls {
                        let key = (scope.clone(), decl.name.to_uppercase());

                        if let Some(ty) = &decl.ty {
                            // A declared type and a type suffix must agree, or
                            // there is no telling which the program meant. The
                            // same check has always guarded a FUNCTION's result
                            // type; DIM accepted the contradiction silently.
                            if decl.name.ends_with(|c| "%&!#$".contains(c))
                                && !matches!(ty, TypeRef::Record(_))
                                && DataType::from_type_ref(ty) != DataType::from_suffix(&decl.name)
                            {
                                self.error(
                                    stmt.line,
                                    format!(
                                        "'{}' is declared AS a different type than its name's suffix",
                                        decl.name
                                    ),
                                );
                            }
                            if let TypeRef::Record(r) = ty
                                && !self.symbols.records.contains_key(normalized(r))
                            {
                                self.error(stmt.line, format!("undefined TYPE '{}'", r));
                            }
                            let is_arr = decl.dimensions.is_some();
                            let already = if is_arr {
                                self.symbols.typed_arrays.contains_key(&key)
                            } else {
                                self.symbols.typed_vars.contains_key(&key)
                            };
                            if already && !is_redim {
                                self.error(
                                    stmt.line,
                                    format!("'{}' is already declared", decl.name),
                                );
                            }
                            if is_arr {
                                self.symbols.typed_arrays.insert(key.clone(), ty.clone());
                            } else {
                                self.symbols.typed_vars.insert(key.clone(), ty.clone());
                            }
                        }

                        let Some(dims) = &decl.dimensions else {
                            continue;
                        };
                        if dims.is_empty() {
                            self.error(
                                stmt.line,
                                format!("array '{}' needs at least one dimension", decl.name),
                            );
                        }
                        if let Some(prev) = self.symbols.arrays.get(&key) {
                            if !is_redim && !self.erased.contains(&key.1) {
                                self.error(
                                    stmt.line,
                                    format!("array '{}' is already declared", decl.name),
                                );
                            } else if prev.rank != dims.len() {
                                let rank = format!(
                                    "{} dimension{}",
                                    prev.rank,
                                    if prev.rank == 1 { "" } else { "s" }
                                );
                                // PRESERVE may change only the last dimension's
                                // upper bound -- QuickBASIC's rule, since that is
                                // the change that keeps every element where it
                                // was -- and codegen checks that at run time.
                                // The rank is the part sema can see.
                                let message = if preserve {
                                    format!(
                                        "REDIM PRESERVE of '{}' must keep its {}; only the last one's upper bound may change",
                                        decl.name, rank
                                    )
                                } else {
                                    format!("REDIM of '{}' must keep its {}", decl.name, rank)
                                };
                                self.error(stmt.line, message);
                            }
                        }
                        let has_lower = decl.lowers.iter().any(Option::is_some)
                            || self.symbols.arrays.get(&key).is_some_and(|a| a.has_lower);
                        self.symbols.arrays.insert(
                            key,
                            ArrayInfo {
                                rank: dims.len(),
                                line: stmt.line,
                                has_lower,
                                implicit: false,
                            },
                        );
                    }
                }
                StmtKind::Sub {
                    name, params, body, ..
                }
                | StmtKind::Function {
                    name, params, body, ..
                } => {
                    let is_function = matches!(stmt.kind, StmtKind::Function { .. });
                    let ret_ty = match &stmt.kind {
                        StmtKind::Function { ret_ty, .. } => ret_ty.clone(),
                        _ => None,
                    };

                    // A declared result type and a type suffix must agree, or
                    // there is no telling which the program meant.
                    if let Some(ty) = &ret_ty {
                        let declared = DataType::from_type_ref(ty);
                        let suffixed = DataType::from_suffix(name);
                        if name.ends_with(|c| "%&!#$".contains(c)) && declared != suffixed {
                            self.error(
                                stmt.line,
                                format!(
                                    "'{}' is declared AS a different type than its name's suffix",
                                    name
                                ),
                            );
                        }
                    }
                    self.check_variable_length_strings(name, params, ret_ty.as_ref(), stmt.line);
                    if scope != &Scope::Module {
                        self.error(
                            stmt.line,
                            format!("'{}' cannot be defined inside another procedure", name),
                        );
                    }
                    if let Some(prev) = self.symbols.procs.get(name) {
                        let prev_line = prev.line;
                        self.error_with_note(
                            stmt.line,
                            format!("'{}' is already defined", name),
                            format!("previous definition is on line {}", prev_line),
                        );
                    }
                    self.symbols.procs.insert(
                        name.clone(),
                        ProcInfo {
                            is_function,
                            params: params.clone(),
                            ret_ty,
                            line: stmt.line,
                        },
                    );
                    if matches!(
                        stmt.kind,
                        StmtKind::Sub {
                            is_static: true,
                            ..
                        } | StmtKind::Function {
                            is_static: true,
                            ..
                        }
                    ) {
                        self.symbols.static_procs.insert(name.to_uppercase());
                    }
                    if matches!(stmt.kind, StmtKind::Function { def_fn: true, .. }) {
                        self.symbols.def_fns.insert(name.to_uppercase());
                    }
                    // An array parameter is an array of the procedure's own,
                    // as many dimensions as the body subscripts it with -- the
                    // declaration (`A()`) does not say. Its bounds are the
                    // caller's, so it may have a lower bound.
                    for p in params.iter().filter(|p| p.array) {
                        let rank = subscript_count(body, &p.name);
                        self.symbols.arrays.insert(
                            (Scope::Proc(name.clone()), p.name.to_uppercase()),
                            ArrayInfo {
                                rank: rank.unwrap_or(1),
                                line: stmt.line,
                                has_lower: true,
                                implicit: false,
                            },
                        );
                        if rank.is_none() {
                            self.unranked_array_params
                                .insert((name.to_uppercase(), p.name.to_uppercase()));
                        }
                        if let Some(ty) = &p.ty {
                            if let TypeRef::Record(r) = ty
                                && !self.symbols.records.contains_key(normalized(r))
                            {
                                self.error(
                                    stmt.line,
                                    format!("parameter '{}' uses undefined TYPE '{}'", p.name, r),
                                );
                            }
                            self.symbols.typed_arrays.insert(
                                (Scope::Proc(name.clone()), p.name.to_uppercase()),
                                ty.clone(),
                            );
                        }
                    }
                    // A parameter with an AS clause is a typed variable inside
                    // the body, so field access on it resolves.
                    for p in params.iter().filter(|p| !p.array) {
                        if let Some(ty) = &p.ty {
                            if let TypeRef::Record(r) = ty
                                && !self.symbols.records.contains_key(normalized(r))
                            {
                                self.error(
                                    stmt.line,
                                    format!("parameter '{}' uses undefined TYPE '{}'", p.name, r),
                                );
                            }
                            self.symbols.typed_vars.insert(
                                (Scope::Proc(name.clone()), p.name.to_uppercase()),
                                ty.clone(),
                            );
                        }
                    }
                    self.collect(body, &Scope::Proc(name.clone()));
                }
                _ => {
                    for body in child_bodies(stmt) {
                        self.collect(body, scope);
                    }
                }
            }
        }
    }

    /// Refuse a `RETURN` in a program that contains no `GOSUB`.
    ///
    /// codegen defines the GOSUB return stack only when it has seen a GOSUB, so
    /// a lone RETURN emitted a reference to `_gosub_sp` that nothing defined and
    /// the user was handed `ld: undefined reference to _gosub_sp`. Reaching the
    /// linker with a name the compiler invented is exactly what this pass exists
    /// to prevent.
    ///
    /// The check is deliberately whole-program rather than per-path: deciding
    /// whether a particular RETURN can be reached from a particular GOSUB needs
    /// the control flow, and GOTO makes that undecidable. "No GOSUB at all" is
    /// sound, and it is the shape a mistake actually takes.
    pub(super) fn check_return_has_a_gosub(&mut self, stmts: &[Stmt]) {
        let mut has_gosub = false;
        let mut first_return = None;
        walk_stmts(stmts, &mut |stmt| match &stmt.kind {
            StmtKind::Gosub(_) | StmtKind::OnGosub { .. } => has_gosub = true,
            StmtKind::Return(_) if first_return.is_none() => first_return = Some(stmt.line),
            _ => {}
        });
        if let (false, Some(line)) = (has_gosub, first_return) {
            self.error_with_note(
                line,
                "RETURN without GOSUB".to_string(),
                "RETURN ends a GOSUB; use EXIT SUB or EXIT FUNCTION to leave a procedure"
                    .to_string(),
            );
        }
    }

    /// RESUME needs an ON ERROR to return from.
    ///
    /// Modelled on `check_return_has_a_gosub`, and for the same reason: on its
    /// own a RESUME compiles to a jump through a table that a non-trapping
    /// program never emits, so the failure would be a link error rather than a
    /// diagnosis.
    pub(super) fn check_resume_has_a_handler(&mut self, stmts: &[Stmt]) {
        let mut has_handler = false;
        let mut first_resume = None;
        walk_stmts(stmts, &mut |stmt| match &stmt.kind {
            StmtKind::OnError(_) => has_handler = true,
            StmtKind::Resume(_) if first_resume.is_none() => first_resume = Some(stmt.line),
            _ => {}
        });
        if let (false, Some(line)) = (has_handler, first_resume) {
            self.error_with_note(
                line,
                "RESUME without an error handler".to_string(),
                "RESUME ends an ON ERROR handler; this program has no ON ERROR".to_string(),
            );
        }
    }

    /// Refuse a name declared as an array and also as a procedure or builtin.
    ///
    /// `A(1)` reaches the compiler as one shape and has to become one thing.
    /// Sema resolved such a clash in favour of the array and codegen in favour
    /// of the procedure, and the parser's DIM-order heuristic hid the
    /// disagreement for as long as it lasted. `DIM F(5)` alongside
    /// `FUNCTION F(X)` compiled silently; so did `DIM LEN(5)`, where codegen's
    /// builtin table would answer first and the array would never be read.
    ///
    /// Rather than pick an order and document it, refuse the program: nobody
    /// writes this on purpose, and either resolution surprises somebody.
    pub(super) fn check_name_collisions(&mut self) {
        let arrays: Vec<(Scope, String, u32)> = self
            .symbols
            .arrays
            .iter()
            .map(|((scope, name), info)| (scope.clone(), name.clone(), info.line))
            .collect();

        for (_, name, line) in arrays {
            if let Some(proc_info) = self.symbols.procs.get(&name) {
                let kind = if proc_info.is_function {
                    "FUNCTION"
                } else {
                    "SUB"
                };
                let proc_line = proc_info.line;
                self.error_with_note(
                    line,
                    format!("'{}' is declared both as an array and as a {}", name, kind),
                    format!("the {} is on line {}", kind, proc_line),
                );
            } else if builtin(&name).is_some() {
                self.error(
                    line,
                    format!(
                        "'{}' is the name of a built-in function and cannot also be an array",
                        name
                    ),
                );
            }
        }
    }

    // Pass 2: resolve `A(1)` against the symbol table

    /// Turn every `FnCall` naming an array into an `ArrayAccess`.
    ///
    /// The parser emits `FnCall` for all of `name(args)`, because at that point
    /// nothing knows whether `name` is an array, a procedure or a builtin. Here
    /// the symbol table is complete and scoped, so the question has one answer
    /// regardless of where the `DIM` was written.
    ///
    /// Doing it as a rewrite keeps `ArrayAccess` in the AST that codegen sees,
    /// which matters for more than tidiness: `expr_is_call_free` treats every
    /// `FnCall` as opaque, so leaving array reads as calls would silently
    /// disable FOR-counter promotion, and `walk_array_uses` collects names only
    /// from `ArrayAccess`, so loop-invariant descriptor hoisting would stop
    /// firing. Both would have been invisible except as lost performance.
    pub(super) fn resolve_array_accesses(&mut self, stmts: &mut [Stmt], scope: &Scope) {
        for stmt in stmts {
            if let StmtKind::Call { name, args } = &mut stmt.kind {
                Self::resolve_args(&self.symbols, name, args, scope);
            } else {
                for_each_expr_mut(stmt, &mut |e| Self::resolve_expr(&self.symbols, e, scope));
            }

            // Nested bodies, entering procedure scope where there is one.
            match &mut stmt.kind {
                StmtKind::Sub { name, body, .. } | StmtKind::Function { name, body, .. } => {
                    // `clone`, not `to_uppercase`: the lexer already uppercased
                    // it, and `collect` and `check` build this scope the same
                    // way -- a scope key that normalized differently from
                    // theirs would simply fail to match.
                    let inner = Scope::Proc(name.clone());
                    self.resolve_array_accesses(body, &inner);
                }
                StmtKind::If {
                    then_branch,
                    else_branch,
                    ..
                } => {
                    self.resolve_array_accesses(then_branch, scope);
                    if let Some(eb) = else_branch {
                        self.resolve_array_accesses(eb, scope);
                    }
                }
                StmtKind::SelectCase { cases, .. } => {
                    for (_, body) in cases {
                        self.resolve_array_accesses(body, scope);
                    }
                }
                StmtKind::For { body, .. }
                | StmtKind::While { body, .. }
                | StmtKind::DoLoop { body, .. } => self.resolve_array_accesses(body, scope),
                _ => {}
            }
        }
    }

    /// Rewrite the arguments of a call to `name`. One in parentheses keeps
    /// them only for a by-reference scalar parameter of a user procedure,
    /// where they make it a copy; for any other parameter, and a builtin's,
    /// they are only grouping, so a record or array is still passed itself.
    pub(super) fn resolve_args(symbols: &Symbols, name: &str, args: &mut [Expr], scope: &Scope) {
        let params = symbols.procs.get(normalized(name)).map(|p| &p.params[..]);
        for (i, a) in args.iter_mut().enumerate() {
            let by_ref = params
                .and_then(|ps| ps.get(i))
                .is_some_and(|p| !p.byval && !p.array && !matches!(p.ty, Some(TypeRef::Record(_))));
            match a {
                Expr::Paren(inner) if by_ref => Self::resolve_expr(symbols, inner, scope),
                _ => Self::resolve_expr(symbols, a, scope),
            }
        }
    }

    /// Rewrite one expression tree, innermost first.
    pub(super) fn resolve_expr(symbols: &Symbols, expr: &mut Expr, scope: &Scope) {
        match expr {
            Expr::Literal(_) | Expr::Variable(_) => return,
            Expr::Unary { operand, .. } => Self::resolve_expr(symbols, operand, scope),
            Expr::Binary { left, right, .. } => {
                Self::resolve_expr(symbols, left, scope);
                Self::resolve_expr(symbols, right, scope);
            }
            Expr::Field { base, .. } => Self::resolve_expr(symbols, base, scope),
            Expr::ArrayAccess { indices, .. } => {
                for i in indices {
                    Self::resolve_expr(symbols, i, scope);
                }
            }
            Expr::FnCall { name, args } => Self::resolve_args(symbols, name, args, scope),
            // Only grouping, which the tree already records.
            Expr::Paren(inner) => {
                Self::resolve_expr(symbols, inner, scope);
                *expr = std::mem::replace(&mut **inner, Expr::Literal(Literal::Integer(0)));
                return;
            }
        }

        // A procedure wins over an array of the same name, matching what
        // codegen has always done; `check_name_collisions` refuses the program
        // that makes the two disagree, so the order is unobservable.
        if let Expr::FnCall { name, args } = expr {
            let upper = normalized(name);
            if !symbols.procs.contains_key(upper) && symbols.lookup_array(scope, upper).is_some() {
                *expr = Expr::ArrayAccess {
                    name: std::mem::take(name),
                    indices: std::mem::take(args),
                };
            }
        }
    }

    /// Fold a constant expression, or return None when it is not constant.
    ///
    /// Small on purpose: literals, references to earlier CONSTs, and the
    /// arithmetic that appears in real constant declarations. It folds in the
    /// types the program's own arithmetic uses, so `300 * 300` is an INTEGER
    /// product and overflows, as it would at run time -- the fold used to
    /// widen it to 90000. An overflow sets `fold_overflowed` and yields None.
    pub(super) fn const_eval(&self, e: &Expr) -> Option<Literal> {
        let overflow = || {
            self.fold_overflowed.set(true);
            None
        };
        match e {
            Expr::Literal(l) => Some(l.clone()),
            Expr::Variable(n) => self.symbols.consts.get(normalized(n)).cloned(),
            Expr::Paren(inner) => self.const_eval(inner),
            Expr::Unary {
                op: UnaryOp::Neg,
                operand,
            } => match self.const_eval(operand)? {
                // Typed by size, so -32768 comes back an INTEGER.
                Literal::Integer(n) => Some(Literal::Integer(-n)),
                Literal::Long(n) if n == i64::from(i32::MIN) => overflow(),
                Literal::Long(n) => Some(Literal::Long(-n)),
                Literal::Single(f) => Some(Literal::Single(-f)),
                Literal::Float(f) => Some(Literal::Float(-f)),
                Literal::String(_) => None,
            },
            Expr::Binary { op, left, right } => {
                let (l, r) = (self.const_eval(left)?, self.const_eval(right)?);
                let (lt, rt) = (l.numeric_type()?, r.numeric_type()?);
                let (a, b) = (l.as_f64()?, r.as_f64()?);
                let int_of = |x: &Literal| match x {
                    Literal::Integer(n) | Literal::Long(n) => Some(*n),
                    _ => None,
                };
                match op {
                    BinaryOp::Div => {
                        if b == 0.0 {
                            return None;
                        }
                        let q = a / b;
                        if q.is_finite() {
                            Some(Literal::Float(q))
                        } else {
                            overflow()
                        }
                    }
                    // `\` and MOD convert their operands to LONG, rounding.
                    BinaryOp::IntDiv | BinaryOp::Mod => {
                        let round = |x: f64| {
                            let r = x.round_ties_even();
                            (r >= f64::from(i32::MIN) && r <= f64::from(i32::MAX))
                                .then_some(r as i64)
                        };
                        let (Some(x), Some(y)) = (round(a), round(b)) else {
                            return overflow();
                        };
                        if y == 0 {
                            return None;
                        }
                        let v = if *op == BinaryOp::IntDiv {
                            x / y
                        } else {
                            x % y
                        };
                        if i32::try_from(v).is_err() {
                            return overflow();
                        }
                        Some(Literal::Long(v))
                    }
                    BinaryOp::Add | BinaryOp::Sub | BinaryOp::Mul => {
                        let ty = [lt, rt]
                            .into_iter()
                            .max_by_key(|t| match t {
                                DataType::Integer => 0,
                                DataType::Long => 1,
                                DataType::Single => 2,
                                _ => 3,
                            })
                            .expect("two types");
                        match ty {
                            DataType::Integer | DataType::Long => {
                                let (x, y) = (int_of(&l)?, int_of(&r)?);
                                let v = match op {
                                    BinaryOp::Add => x + y,
                                    BinaryOp::Sub => x - y,
                                    _ => x * y,
                                };
                                if ty == DataType::Integer {
                                    if i16::try_from(v).is_err() {
                                        return overflow();
                                    }
                                    Some(Literal::Integer(v))
                                } else {
                                    if i32::try_from(v).is_err() {
                                        return overflow();
                                    }
                                    Some(Literal::Long(v))
                                }
                            }
                            _ => {
                                let v = match op {
                                    BinaryOp::Add => a + b,
                                    BinaryOp::Sub => a - b,
                                    _ => a * b,
                                };
                                if ty == DataType::Single {
                                    let v = v as f32;
                                    if !v.is_finite() {
                                        return overflow();
                                    }
                                    Some(Literal::Single(f64::from(v)))
                                } else if v.is_finite() {
                                    Some(Literal::Float(v))
                                } else {
                                    overflow()
                                }
                            }
                        }
                    }
                    _ => None,
                }
            }
            _ => None,
        }
    }
}
