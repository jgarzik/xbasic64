//! DEFINT/DEFLNG/DEFSNG/DEFDBL/DEFSTR default-type rewriting

// Copyright (c) 2025-2026 Jeff Garzik
// SPDX-License-Identifier: MIT

use super::*;

/// name has to read the same at its definition and at every call, so both are
/// excluded together rather than half-rewritten.
pub(super) fn apply_default_types(program: &mut Program) {
    let table = collect_def_types(&program.statements);
    if table.iter().all(|t| *t == DataType::Double) {
        return; // no DEF* in the program, or all of them redundant
    }
    let procs = procedure_names(&program.statements);
    let as_typed = collect_as_typed(&program.statements);
    rewrite_names(
        &mut program.statements,
        &Scope::Module,
        &table,
        &procs,
        &as_typed,
    );
}

/// Names explicitly declared with `AS`, per scope, separated into scalars and
/// arrays so `DEF*` never appends a suffix to an explicitly typed variable,
/// record, array, or parameter.
#[derive(Default)]
struct AsTyped {
    module: NameSets,
    shared_all: NameSets,
    procs: HashMap<String, NameSets>,
    /// Procedure-local untyped parameters/locals that shadow any module-level
    /// `AS`-typed declaration of the same name.
    proc_untyped: HashMap<String, NameSets>,
    proc_shared: HashMap<String, NameSets>,
    def_fns: HashSet<String>,
}

impl AsTyped {
    fn is_typed(&self, scope: &Scope, name: &str, array: bool) -> bool {
        match scope {
            Scope::Module => self.module.contains(name, array),
            Scope::Proc(p) => {
                let up = p.to_uppercase();
                if self.procs.get(&up).is_some_and(|s| s.contains(name, array)) {
                    return true;
                }
                if self
                    .proc_untyped
                    .get(&up)
                    .is_some_and(|s| s.contains(name, array))
                {
                    return false;
                }
                let shares = self.def_fns.contains(&up)
                    || self.shared_all.contains(name, array)
                    || self
                        .proc_shared
                        .get(&up)
                        .is_some_and(|s| s.contains(name, array));
                shares && self.module.contains(name, array)
            }
        }
    }
}

fn collect_as_typed(stmts: &[Stmt]) -> AsTyped {
    fn walk(stmts: &[Stmt], scope: &Scope, out: &mut AsTyped) {
        for stmt in stmts {
            match &stmt.kind {
                StmtKind::Dim { shared, decls } => {
                    for d in decls {
                        let is_arr = d.dimensions.is_some();
                        if *shared && *scope == Scope::Module {
                            out.shared_all.insert(&d.name, is_arr);
                        }
                        if d.ty.is_some() {
                            match scope {
                                Scope::Module => out.module.insert(&d.name, is_arr),
                                Scope::Proc(p) => out
                                    .procs
                                    .entry(p.to_uppercase())
                                    .or_default()
                                    .insert(&d.name, is_arr),
                            }
                        } else if let Scope::Proc(p) = scope
                            && !*shared
                        {
                            out.proc_untyped
                                .entry(p.to_uppercase())
                                .or_default()
                                .insert(&d.name, is_arr);
                        }
                    }
                }
                StmtKind::Redim { decls, .. } => {
                    for d in decls {
                        if d.ty.is_some() {
                            let is_arr = d.dimensions.is_some();
                            match scope {
                                Scope::Module => out.module.insert(&d.name, is_arr),
                                Scope::Proc(p) => out
                                    .procs
                                    .entry(p.to_uppercase())
                                    .or_default()
                                    .insert(&d.name, is_arr),
                            }
                        }
                    }
                }
                StmtKind::Shared(items) => {
                    if let Scope::Proc(p) = scope {
                        let entry = out.proc_shared.entry(p.to_uppercase()).or_default();
                        for item in items {
                            entry.insert(&item.name, item.array);
                        }
                    }
                }
                StmtKind::Static(items) => {
                    if let Scope::Proc(p) = scope {
                        let up = p.to_uppercase();
                        for item in items {
                            if item.ty.is_some() {
                                out.procs
                                    .entry(up.clone())
                                    .or_default()
                                    .insert(&item.name, item.array);
                            } else {
                                out.proc_untyped
                                    .entry(up.clone())
                                    .or_default()
                                    .insert(&item.name, item.array);
                            }
                        }
                    }
                }
                StmtKind::Sub {
                    name, params, body, ..
                }
                | StmtKind::Function {
                    name, params, body, ..
                } => {
                    let up = name.to_uppercase();
                    if matches!(stmt.kind, StmtKind::Function { def_fn: true, .. }) {
                        out.def_fns.insert(up.clone());
                    }
                    let typed_entry = out.procs.entry(up.clone()).or_default();
                    let untyped_entry = out.proc_untyped.entry(up.clone()).or_default();
                    for p in params {
                        if p.ty.is_some() {
                            typed_entry.insert(&p.name, p.array);
                        } else {
                            untyped_entry.insert(&p.name, p.array);
                        }
                    }
                    walk(body, &Scope::Proc(up), out);
                }
                _ => {
                    for body in child_bodies(stmt) {
                        walk(body, scope, out);
                    }
                }
            }
        }
    }
    let mut out = AsTyped::default();
    walk(stmts, &Scope::Module, &mut out);
    out
}

/// The default type for each initial letter, `A` first.
///
/// GW-BASIC applies a `DEF*` from where it appears onwards; this applies it to
/// the whole program. In practice these sit on a listing's first line, and a
/// name whose type changed halfway through a program would be a different
/// variable in every place that reads it.
fn collect_def_types(stmts: &[Stmt]) -> [DataType; 26] {
    let mut table = [DataType::Double; 26];
    walk_stmts(stmts, &mut |stmt| {
        if let StmtKind::DefType { ty, ranges } = &stmt.kind {
            for (first, last) in ranges {
                for c in *first..=*last {
                    table[(c as u8 - b'A') as usize] = *ty;
                }
            }
        }
    });
    table
}

/// Every SUB and FUNCTION name in the program, upper-cased.
fn procedure_names(stmts: &[Stmt]) -> HashSet<String> {
    let mut names = HashSet::new();
    walk_stmts(stmts, &mut |stmt| match &stmt.kind {
        StmtKind::Sub { name, .. } | StmtKind::Function { name, .. } => {
            names.insert(name.clone());
        }
        _ => {}
    });
    names
}

/// The suffix `name` should carry, or `None` to leave it alone.
fn defaulted(name: &str, table: &[DataType; 26], procs: &HashSet<String>) -> Option<String> {
    if name.ends_with(['%', '&', '!', '#', '$']) {
        return None; // an explicit suffix always wins
    }
    // A procedure, a builtin, and a GW-BASIC name this compiler refuses are
    // all names that do not denote a variable, so none of them takes a default
    // type. The third was missing: `DEFINT A-Z` renamed `ERROR` to `ERROR%`,
    // `unsupported_reason` looks the unsuffixed spelling up and missed, and
    // `ON ERROR GOTO 100` went back to compiling as a computed GOTO on a
    // variable that is always zero -- the exact silent fall-through the
    // UNSUPPORTED table exists to prevent.
    if procs.contains(name) || builtin(name).is_some() || unsupported_reason(name).is_some() {
        return None;
    }
    let first = name.chars().next()?;
    if !first.is_ascii_uppercase() {
        return None;
    }
    let suffix = match table[(first as u8 - b'A') as usize] {
        DataType::Integer => '%',
        DataType::Long => '&',
        DataType::Single => '!',
        DataType::String => '$',
        DataType::Double => return None, // already the default
    };
    Some(format!("{}{}", name, suffix))
}

/// Rewrite every name that denotes a variable or an array.
///
/// Record field names and TYPE names are deliberately absent: a field's type
/// comes from its own `AS` clause, and a TYPE name is not a value at all.
/// Names declared with `AS` in the current scope are also left alone.
fn rewrite_names(
    stmts: &mut [Stmt],
    scope: &Scope,
    table: &[DataType; 26],
    procs: &HashSet<String>,
    as_typed: &AsTyped,
) {
    fn maybe_default(
        name: &str,
        is_array: bool,
        scope: &Scope,
        table: &[DataType; 26],
        procs: &HashSet<String>,
        as_typed: &AsTyped,
    ) -> Option<String> {
        if as_typed.is_typed(scope, name, is_array) {
            return None;
        }
        defaulted(name, table, procs)
    }

    fn expr(
        e: &mut Expr,
        scope: &Scope,
        table: &[DataType; 26],
        procs: &HashSet<String>,
        as_typed: &AsTyped,
    ) {
        match e {
            Expr::Variable(name) => {
                if let Some(renamed) = maybe_default(name, false, scope, table, procs, as_typed) {
                    *name = renamed;
                }
            }
            Expr::ArrayAccess { name, .. } | Expr::FnCall { name, .. } => {
                if let Some(renamed) = maybe_default(name, true, scope, table, procs, as_typed) {
                    *name = renamed;
                }
            }
            _ => {}
        }
        match e {
            Expr::Unary { operand, .. } | Expr::Paren(operand) => {
                expr(operand, scope, table, procs, as_typed)
            }
            Expr::Binary { left, right, .. } => {
                expr(left, scope, table, procs, as_typed);
                expr(right, scope, table, procs, as_typed);
            }
            Expr::Field { base, .. } => expr(base, scope, table, procs, as_typed),
            Expr::ArrayAccess { indices, .. } => indices
                .iter_mut()
                .for_each(|i| expr(i, scope, table, procs, as_typed)),
            Expr::FnCall { args, .. } => args
                .iter_mut()
                .for_each(|a| expr(a, scope, table, procs, as_typed)),
            Expr::Literal(_) | Expr::Variable(_) => {}
        }
    }

    fn lvalue(
        lv: &mut LValue,
        scope: &Scope,
        table: &[DataType; 26],
        procs: &HashSet<String>,
        as_typed: &AsTyped,
    ) {
        let is_arr = lv.indices.is_some();
        if let Some(renamed) = maybe_default(&lv.name, is_arr, scope, table, procs, as_typed) {
            lv.name = renamed;
        }
    }

    for stmt in stmts.iter_mut() {
        // Every expression the statement holds, including those inside the
        // LValues it owns -- `for_each_expr_mut` already visits both.
        for_each_expr_mut(stmt, &mut |e| expr(e, scope, table, procs, as_typed));

        // The names a statement carries outside an expression, including the
        // LValues `for_each_expr_mut` does not reach.
        match &mut stmt.kind {
            StmtKind::Let { name, indices, .. } => {
                if let Some(renamed) =
                    maybe_default(name, indices.is_some(), scope, table, procs, as_typed)
                {
                    *name = renamed;
                }
            }
            StmtKind::Const { name, .. } => {
                if let Some(renamed) = maybe_default(name, false, scope, table, procs, as_typed) {
                    *name = renamed;
                }
            }
            StmtKind::For { var, .. } => {
                if let Some(renamed) = maybe_default(var, false, scope, table, procs, as_typed) {
                    *var = renamed;
                }
            }
            StmtKind::Dim { decls, .. } | StmtKind::Redim { decls, .. } => {
                for d in decls.iter_mut() {
                    // A declarator with an `AS` clause states its own type.
                    if d.ty.is_none()
                        && let Some(renamed) = maybe_default(
                            &d.name,
                            d.dimensions.is_some(),
                            scope,
                            table,
                            procs,
                            as_typed,
                        )
                    {
                        d.name = renamed;
                    }
                }
            }
            StmtKind::Shared(items) | StmtKind::Static(items) => {
                for item in items.iter_mut() {
                    if item.ty.is_none()
                        && let Some(renamed) =
                            maybe_default(&item.name, item.array, scope, table, procs, as_typed)
                    {
                        item.name = renamed;
                    }
                }
            }
            StmtKind::Sub { name, params, .. }
            | StmtKind::Function { name, params, .. }
            | StmtKind::Declare { name, params, .. } => {
                let proc_scope = Scope::Proc(name.to_uppercase());
                for p in params.iter_mut() {
                    if p.ty.is_none()
                        && let Some(renamed) =
                            maybe_default(&p.name, p.array, &proc_scope, table, procs, as_typed)
                    {
                        p.name = renamed;
                    }
                }
            }
            StmtKind::Erase(names) => {
                for name in names.iter_mut() {
                    if let Some(renamed) = maybe_default(name, true, scope, table, procs, as_typed)
                    {
                        *name = renamed;
                    }
                }
            }
            StmtKind::RaiseError(_) => {}
            StmtKind::OnError(_) | StmtKind::Resume(_) => {}
            StmtKind::Input { vars, .. } | StmtKind::Read(vars) => vars
                .iter_mut()
                .for_each(|v| lvalue(v, scope, table, procs, as_typed)),
            StmtKind::LineInput { var, .. } => lvalue(var, scope, table, procs, as_typed),
            StmtKind::Swap(a, b) => {
                lvalue(a, scope, table, procs, as_typed);
                lvalue(b, scope, table, procs, as_typed);
            }
            StmtKind::MidAssign { target, .. }
            | StmtKind::FieldAssign { target, .. }
            | StmtKind::SetField { target, .. } => lvalue(target, scope, table, procs, as_typed),
            StmtKind::Field { fields, .. } => fields
                .iter_mut()
                .for_each(|f| lvalue(&mut f.target, scope, table, procs, as_typed)),
            StmtKind::GetPut { target, .. } => {
                if let Some(t) = target {
                    lvalue(t, scope, table, procs, as_typed);
                }
            }

            // Nothing outside an expression to rename. A procedure call names
            // a procedure, a GOTO names a label, and neither is a variable.
            StmtKind::Label(_)
            | StmtKind::LabelName(_)
            | StmtKind::Print { .. }
            | StmtKind::If { .. }
            | StmtKind::While { .. }
            | StmtKind::DoLoop { .. }
            | StmtKind::Goto(_)
            | StmtKind::Gosub(_)
            | StmtKind::Return(_)
            | StmtKind::OnGoto { .. }
            | StmtKind::OnGosub { .. }
            | StmtKind::Call { .. }
            | StmtKind::ExitLoop(_)
            | StmtKind::ExitProc
            | StmtKind::OptionBase(_)
            | StmtKind::TypeDef { .. }
            | StmtKind::Data(_)
            | StmtKind::DefType { .. }
            | StmtKind::Beep
            | StmtKind::Locate { .. }
            | StmtKind::Color { .. }
            | StmtKind::Randomize(_)
            | StmtKind::Restore(_)
            | StmtKind::Cls(_)
            | StmtKind::Clear(_)
            | StmtKind::SelectCase { .. }
            | StmtKind::End
            | StmtKind::Stop
            | StmtKind::Open { .. }
            | StmtKind::Close { .. }
            | StmtKind::Width { .. }
            | StmtKind::Seek { .. }
            | StmtKind::Lock { .. }
            | StmtKind::Kill(_)
            | StmtKind::Name { .. }
            | StmtKind::Mkdir(_)
            | StmtKind::Rmdir(_)
            | StmtKind::Chdir(_)
            | StmtKind::Environ(_)
            | StmtKind::Shell(_)
            | StmtKind::Sleep(_) => {}
        }

        // Nested bodies.
        match &mut stmt.kind {
            StmtKind::If {
                then_branch,
                else_branch,
                ..
            } => {
                rewrite_names(then_branch, scope, table, procs, as_typed);
                if let Some(eb) = else_branch {
                    rewrite_names(eb, scope, table, procs, as_typed);
                }
            }
            StmtKind::SelectCase { cases, .. } => {
                for (_, body) in cases.iter_mut() {
                    rewrite_names(body, scope, table, procs, as_typed);
                }
            }
            StmtKind::For { body, .. }
            | StmtKind::While { body, .. }
            | StmtKind::DoLoop { body, .. } => {
                rewrite_names(body, scope, table, procs, as_typed);
            }
            StmtKind::Sub { name, body, .. } | StmtKind::Function { name, body, .. } => {
                let proc_scope = Scope::Proc(name.to_uppercase());
                rewrite_names(body, &proc_scope, table, procs, as_typed);
            }
            _ => {}
        }
    }
}
