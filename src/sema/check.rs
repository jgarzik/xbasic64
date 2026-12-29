//! Pass 3: statement, call, declaration, and lvalue checking

// Copyright (c) 2025-2026 Jeff Garzik
// SPDX-License-Identifier: MIT

use super::*;

impl Analyzer {
    // Pass 3: check uses

    pub(super) fn check(&mut self, stmts: &[Stmt], scope: &Scope) {
        for stmt in stmts {
            self.check_stmt(stmt, scope);
        }
    }

    pub(super) fn check_stmt(&mut self, stmt: &Stmt, scope: &Scope) {
        let line = stmt.line;
        match &stmt.kind {
            StmtKind::Let {
                name,
                indices,
                value,
            } => {
                self.check_expr(value, scope, line);
                // A bare mention of these is a call, so letting one also name a
                // variable would make the write and the read mean different
                // things.
                if indices.is_none() && is_zero_arg_builtin(name) {
                    self.error(
                        line,
                        format!(
                            "'{}' is a built-in function and cannot be assigned to",
                            name.to_uppercase()
                        ),
                    );
                }
                // `DATE$ = "01-01-2026"` is a GW-BASIC statement, not the
                // creation of a variable called DATE$.
                if let Some(why) = unsupported_reason(name) {
                    self.error_with_note(
                        line,
                        format!("'{}' is not supported", name.to_uppercase()),
                        why.to_string(),
                    );
                }
                if indices.is_none() {
                    self.reject_const_target(name, line, "an assignment");
                }
                if let Some(idx) = indices {
                    self.check_array_use(name, idx.len(), scope, line);
                    for e in idx {
                        self.check_expr(e, scope, line);
                        self.require_numeric(e, scope, line, "an array subscript");
                    }
                    // An array element is typed by its array's AS clause, or
                    // its name's suffix.
                    if let Some(TypeRef::Record(rname)) = self.symbols.typed_array(scope, name) {
                        let rname = rname.clone();
                        let matches_type = matches!(
                            self.record_type_of(value, scope),
                            Some(TypeRef::Record(sname)) if sname.eq_ignore_ascii_case(&rname)
                        );
                        if !matches_type {
                            self.error(
                                line,
                                format!(
                                    "'{}' elements can only be assigned another {} record",
                                    name, rname
                                ),
                            );
                        }
                    } else {
                        let is_string =
                            self.declared_array_type(name, scope) == Some(DataType::String);
                        self.check_assign_types(name, is_string, value, scope, line);
                    }
                } else if let Some(target_ty) = self.symbols.typed_var(scope, name).cloned() {
                    if !matches!(target_ty, TypeRef::Record(_)) {
                        let is_string = matches!(target_ty, TypeRef::FixedString(_));
                        self.check_assign_types(name, is_string, value, scope, line);
                    }
                    if let TypeRef::Record(rname) = &target_ty {
                        let matches_type = matches!(
                            self.record_type_of(value, scope),
                            Some(TypeRef::Record(sname)) if sname.eq_ignore_ascii_case(rname)
                        );
                        if !matches_type {
                            self.error(
                                line,
                                format!("'{}' can only be assigned another {} record", name, rname),
                            );
                        }
                    }
                } else {
                    let is_string = self.scalar_is_string(name, scope);
                    self.check_assign_types(name, is_string, value, scope, line);
                }
            }
            StmtKind::FieldAssign { target, value } => {
                self.check_expr(value, scope, line);
                // Rebuild the full target (including any array subscripts) so
                // one checker validates subscripts, path, and type match.
                let e = lvalue_as_expr(target);
                if let Some(ty) = self.check_field_path(&e, scope, line) {
                    if matches!(ty, TypeRef::Record(_)) {
                        self.error(line, "cannot assign to a whole record; assign its fields");
                    } else {
                        let is_string = matches!(ty, TypeRef::FixedString(_));
                        self.check_assign_types(
                            &lvalue_text(target),
                            is_string,
                            value,
                            scope,
                            line,
                        );
                    }
                }
            }
            StmtKind::Call { name, args } => {
                self.check_call(name, args, scope, line, true);
            }
            StmtKind::Declare {
                name,
                is_function,
                params,
                ret_ty,
            } => self.check_declare(name, *is_function, params, ret_ty.as_ref(), scope, line),
            StmtKind::Print {
                file_num,
                items,
                using,
                ..
            } => {
                if let Some(file_num) = file_num {
                    self.check_file_num(file_num, scope, line);
                }
                // The format is read at run time, so any string will do.
                if let Some(fmt) = using {
                    self.check_expr(fmt, scope, line);
                    if self.expr_is_string(fmt, scope) == Some(false) {
                        self.error(line, "PRINT USING needs a string format");
                    }
                }
                for item in items {
                    if let PrintItem::Expr(e) = item {
                        self.check_expr(e, scope, line);
                        self.reject_record_value(e, scope, line);
                    }
                }
            }
            StmtKind::Input { file_num, vars, .. } => {
                if let Some(file_num) = file_num {
                    self.check_file_num(file_num, scope, line);
                }
                // The console form checks a whole line against every variable
                // before storing any, in a table of this many fields.
                if vars.len() > MAX_INPUT_VARS {
                    self.error(
                        line,
                        format!("INPUT reads at most {} variables at once", MAX_INPUT_VARS),
                    );
                }
                for var in vars {
                    self.check_lvalue(var, scope, line);
                    self.reject_const_lvalue(var, line, "INPUT");
                }
            }
            StmtKind::LineInput { file_num, var, .. } => {
                if let Some(file_num) = file_num {
                    self.check_file_num(file_num, scope, line);
                }
                self.check_lvalue(var, scope, line);
                self.reject_const_lvalue(var, line, "LINE INPUT");
                // Codegen reads a string and stores it as-is, so a numeric
                // target used to be handed a pointer to reinterpret as a
                // double.
                if self.expr_is_string(&lvalue_as_expr(var), scope) == Some(false) {
                    self.error(
                        line,
                        format!(
                            "LINE INPUT needs a string variable, but '{}' is numeric",
                            var.name
                        ),
                    );
                }
            }
            StmtKind::Read(vars) => {
                for var in vars {
                    self.check_lvalue(var, scope, line);
                    self.reject_const_lvalue(var, line, "READ");
                }
            }
            StmtKind::If {
                condition,
                then_branch,
                else_branch,
            } => {
                self.check_expr(condition, scope, line);
                self.reject_record_value(condition, scope, line);
                self.require_numeric(condition, scope, line, "an IF condition");
                self.check(then_branch, scope);
                if let Some(eb) = else_branch {
                    self.check(eb, scope);
                }
            }
            StmtKind::For {
                var,
                start,
                end,
                step,
                body,
            } => {
                if self.scalar_is_string(var, scope)
                    || matches!(self.symbols.typed_var(scope, var), Some(TypeRef::Record(_)))
                {
                    self.error(line, "a FOR control variable must be numeric");
                }
                self.reject_const_target(var, line, "a FOR loop");
                self.check_expr(start, scope, line);
                self.require_numeric(start, scope, line, "a FOR start value");
                self.check_expr(end, scope, line);
                self.require_numeric(end, scope, line, "a FOR limit");
                if let Some(s) = step {
                    self.check_expr(s, scope, line);
                    self.require_numeric(s, scope, line, "a FOR step");
                }
                self.loops.push(LoopKind::For);
                self.check(body, scope);
                self.loops.pop();
            }
            StmtKind::While { condition, body } => {
                self.check_expr(condition, scope, line);
                self.reject_record_value(condition, scope, line);
                self.require_numeric(condition, scope, line, "a WHILE condition");
                self.loops.push(LoopKind::While);
                self.check(body, scope);
                self.loops.pop();
            }
            StmtKind::DoLoop {
                condition, body, ..
            } => {
                if let Some(c) = condition {
                    self.check_expr(c, scope, line);
                    self.reject_record_value(c, scope, line);
                    self.require_numeric(c, scope, line, "a DO/LOOP condition");
                }
                self.loops.push(LoopKind::Do);
                self.check(body, scope);
                self.loops.pop();
            }
            StmtKind::SelectCase { expr, cases } => {
                self.check_expr(expr, scope, line);
                self.reject_record_value(expr, scope, line);
                let sel_str = self.expr_is_string(expr, scope);
                for (clauses, body) in cases {
                    for clause in clauses.iter().flatten() {
                        let check_case_val = |this: &mut Self, e: &Expr| {
                            this.check_expr(e, scope, line);
                            this.reject_record_value(e, scope, line);
                            if let (Some(s), Some(c)) = (sel_str, this.expr_is_string(e, scope))
                                && s != c
                            {
                                this.error(line, "CASE value does not match SELECT CASE type");
                            }
                        };
                        match clause {
                            CaseClause::Value(e) | CaseClause::Compare(_, e) => {
                                check_case_val(self, e)
                            }
                            CaseClause::Range(lo, hi) => {
                                check_case_val(self, lo);
                                check_case_val(self, hi);
                            }
                        }
                    }
                    self.check(body, scope);
                }
            }
            StmtKind::Goto(target) => self.check_target(target, scope, line, "GOTO"),
            StmtKind::Gosub(target) => self.check_target(target, scope, line, "GOSUB"),
            StmtKind::Return(Some(target)) => self.check_target(target, scope, line, "RETURN"),
            StmtKind::OnGoto { expr, targets } => {
                self.check_expr(expr, scope, line);
                self.reject_record_value(expr, scope, line);
                self.require_numeric(expr, scope, line, "ON ... GOTO");
                for t in targets {
                    self.check_target(t, scope, line, "ON ... GOTO");
                }
            }
            StmtKind::OnGosub { expr, targets } => {
                self.check_expr(expr, scope, line);
                self.reject_record_value(expr, scope, line);
                self.require_numeric(expr, scope, line, "ON ... GOSUB");
                for t in targets {
                    self.check_target(t, scope, line, "ON ... GOSUB");
                }
            }
            StmtKind::Restore(Some(target)) => self.check_restore_target(target, line),
            StmtKind::Dim { decls, .. } => {
                for decl in decls {
                    for d in decl.dimensions.iter().flatten() {
                        self.check_expr(d, scope, line);
                        self.reject_record_value(d, scope, line);
                        self.require_numeric(d, scope, line, "an array bound");
                    }
                    for d in decl.lowers.iter().flatten() {
                        self.check_expr(d, scope, line);
                        self.reject_record_value(d, scope, line);
                        self.require_numeric(d, scope, line, "an array lower bound");
                    }
                }
            }
            StmtKind::Redim { decls, .. } => {
                for decl in decls {
                    let dims = decl.dimensions.as_deref().unwrap_or(&[]);
                    for d in dims.iter().chain(decl.lowers.iter().flatten()) {
                        self.check_expr(d, scope, line);
                        self.reject_record_value(d, scope, line);
                        self.require_numeric(d, scope, line, "an array bound");
                    }
                }
            }
            StmtKind::Sub { name, body, .. } | StmtKind::Function { name, body, .. } => {
                let saved_loops = std::mem::take(&mut self.loops);
                let was_in_proc = std::mem::replace(&mut self.in_proc, true);
                self.check(body, &Scope::Proc(name.clone()));
                self.in_proc = was_in_proc;
                self.loops = saved_loops;
            }
            StmtKind::ExitLoop(kind) => {
                let ok = match kind {
                    LoopKind::For => self.loops.contains(&LoopKind::For),
                    LoopKind::Do => self
                        .loops
                        .iter()
                        .any(|k| matches!(k, LoopKind::Do | LoopKind::While)),
                    LoopKind::While => self.loops.contains(&LoopKind::While),
                };
                if !ok {
                    let msg = match kind {
                        LoopKind::For => "EXIT outside of a FOR loop",
                        LoopKind::Do => "EXIT outside of a DO or WHILE loop",
                        LoopKind::While => "EXIT WHILE outside of a WHILE loop",
                    };
                    self.error(line, msg);
                }
            }
            StmtKind::ExitProc => {
                if !self.in_proc {
                    self.error(line, "EXIT SUB/FUNCTION outside of a procedure");
                }
            }
            StmtKind::Swap(a, b) => {
                for t in [a, b] {
                    self.reject_const_lvalue(t, line, "SWAP");
                    if let Some(indices) = &t.indices {
                        self.check_array_use(&t.name, indices.len(), scope, line);
                        for e in indices {
                            self.check_expr(e, scope, line);
                        }
                    }
                }
                // Compare what the operands *are*, not the suffix of the
                // variable they hang off: for `P.N` the base is a record and
                // carries no suffix, so a string field and a numeric one both
                // looked non-string and the mismatch reached codegen, which
                // stored a string pointer into an INTEGER slot and crashed.
                //
                // And the whole type, not only string against number, which
                // is QuickBASIC's rule: `SWAP A%, B#` converted each value as
                // an assignment would, losing B#'s fraction, and a record
                // against a number reached codegen. A fixed-length string and
                // a variable-length one are both strings, and two records
                // match when they are of one TYPE.
                if let (Some(ta), Some(tb)) = (self.swap_type(a, scope), self.swap_type(b, scope))
                    && !same_swap_type(&ta, &tb)
                {
                    self.error(
                        line,
                        format!(
                            "SWAP requires both values to be the same type, but '{}' is {} and '{}' is {}",
                            lvalue_text(a),
                            describe_type(&ta),
                            lvalue_text(b),
                            describe_type(&tb)
                        ),
                    );
                }
            }
            StmtKind::Open {
                filename, file_num, ..
            } => {
                self.check_expr(filename, scope, line);
                if self.expr_is_string(filename, scope) == Some(false) {
                    self.error(line, "OPEN needs a string filename");
                }
                self.check_file_num(file_num, scope, line);
            }
            StmtKind::Close(file_nums) => {
                for file_num in file_nums {
                    self.check_file_num(file_num, scope, line);
                }
            }
            StmtKind::Width { file_num, width } => {
                if let Some(file_num) = file_num {
                    self.check_file_num(file_num, scope, line);
                }
                self.check_expr(width, scope, line);
                self.require_numeric(width, scope, line, "a width");
            }
            StmtKind::Field { file_num, fields } => {
                self.check_file_num(file_num, scope, line);
                for f in fields {
                    self.check_expr(&f.width, scope, line);
                    self.reject_record_value(&f.width, scope, line);
                    self.require_numeric(&f.width, scope, line, "a FIELD width");
                    self.check_lvalue(&f.target, scope, line);
                    self.reject_const_lvalue(&f.target, line, "FIELD");
                    // A field names a variable-length slice of the record
                    // buffer, so reject non-strings, fixed-length strings
                    // (`AS STRING * n`), and TYPE record fields.
                    let declared = if f.target.indices.is_some() {
                        self.symbols.typed_array(scope, &f.target.name)
                    } else {
                        self.symbols.typed_var(scope, &f.target.name)
                    };
                    if !f.target.fields.is_empty()
                        || matches!(declared, Some(TypeRef::FixedString(1..)))
                    {
                        self.error(
                            line,
                            format!(
                                "FIELD target '{}' must be a variable-length string, not a fixed-length string",
                                f.target.name
                            ),
                        );
                    } else if self.expr_is_string(&lvalue_as_expr(&f.target), scope) == Some(false)
                    {
                        self.error(
                            line,
                            format!("FIELD target '{}' must be a string variable", f.target.name),
                        );
                    }
                }
            }
            StmtKind::SetField {
                target,
                value,
                right,
            } => {
                self.check_expr(value, scope, line);
                let word = if *right { "RSET" } else { "LSET" };
                self.check_lvalue(target, scope, line);
                self.reject_const_lvalue(target, line, word);
                if self.expr_is_string(&lvalue_as_expr(target), scope) == Some(false) {
                    self.error(
                        line,
                        format!("{} needs a string variable, not '{}'", word, target.name),
                    );
                }
                if self.expr_is_string(value, scope) == Some(false) {
                    self.error(line, format!("{} needs a string value", word));
                }
            }
            StmtKind::GetPut {
                file_num,
                record,
                target,
                is_put,
            } => {
                self.check_file_num(file_num, scope, line);
                if let Some(r) = record {
                    self.check_expr(r, scope, line);
                    self.reject_record_value(r, scope, line);
                    self.require_numeric(r, scope, line, "a record number");
                }
                if let Some(t) = target {
                    // Direct GET/PUT accepts scalars, strings, AND whole TYPE
                    // records, so check the target expression without calling
                    // `reject_record_value`.
                    let e = lvalue_as_expr(t);
                    self.check_expr(&e, scope, line);
                    let word = if *is_put { "PUT" } else { "GET" };
                    self.reject_const_lvalue(t, line, word);
                }
            }
            StmtKind::Seek { file_num, pos } => {
                self.check_file_num(file_num, scope, line);
                self.check_expr(pos, scope, line);
                self.reject_record_value(pos, scope, line);
                self.require_numeric(pos, scope, line, "a SEEK position");
            }
            StmtKind::Lock {
                file_num, range, ..
            } => {
                self.check_file_num(file_num, scope, line);
                if let Some((start, end)) = range {
                    self.check_expr(start, scope, line);
                    self.reject_record_value(start, scope, line);
                    self.require_numeric(start, scope, line, "a LOCK start record");
                    if let Some(e) = end {
                        self.check_expr(e, scope, line);
                        self.reject_record_value(e, scope, line);
                        self.require_numeric(e, scope, line, "a LOCK end record");
                    }
                }
            }
            // Codegen skips an ERASE name it cannot resolve, on the grounds
            // that sema has already complained. It had not: this arm did not
            // exist, so `ERASE TOTLA` for `ERASE TOTAL` compiled clean and
            // erased nothing. The lookup is the one every array use gets --
            // the enclosing procedure first, then the module.
            StmtKind::RaiseError(n) => self.check_numeric_operand(n, scope, line, "ERROR"),
            StmtKind::Resume(target) => {
                // A trapped error unwinds to main's frame, so the handler --
                // and the RESUME that ends it -- are module-level code.
                if let Scope::Proc(name) = scope {
                    self.error_with_note(
                        line,
                        format!("RESUME is not allowed inside '{}'", name),
                        "RESUME ends an ON ERROR handler, which is module-level code".to_string(),
                    );
                }
                if let ResumeTarget::At(t) = target {
                    self.check_target(t, scope, line, "RESUME");
                    let at_module_scope = match t {
                        GotoTarget::Line(n) => self.symbols.lines.get(n) == Some(&Scope::Module),
                        GotoTarget::Label(name) => {
                            self.symbols.labels.get(name) == Some(&Scope::Module)
                        }
                    };
                    if !at_module_scope {
                        self.error_with_note(
                            line,
                            "a RESUME target must be at module level".to_string(),
                            "it is reached after the error has unwound out of every procedure"
                                .to_string(),
                        );
                    }
                }
            }
            StmtKind::OnError(target) => {
                // `--unsafe` removes the checks that raise most of what a
                // handler exists to catch, so the pair would leave a handler
                // that looks right and never runs -- the silent wrong answer
                // this compiler refuses everywhere else.
                if !self.checks {
                    self.error_with_note(
                        line,
                        "ON ERROR cannot be used with --unsafe".to_string(),
                        "--unsafe removes the runtime checks the handler would trap".to_string(),
                    );
                }
                // A trapped error unwinds to main's frame before it jumps, so
                // both the statement and its handler have to belong to main.
                if let Scope::Proc(name) = scope {
                    self.error_with_note(
                        line,
                        format!("ON ERROR is not allowed inside '{}'", name),
                        "a trapped error unwinds to module level, so the handler belongs there"
                            .to_string(),
                    );
                }
                let Some(target) = target else {
                    return; // GOTO 0 names no line to check
                };
                self.check_target(target, scope, line, "ON ERROR GOTO");
                let at_module_scope = match target {
                    GotoTarget::Line(n) => self.symbols.lines.get(n) == Some(&Scope::Module),
                    GotoTarget::Label(name) => {
                        self.symbols.labels.get(name) == Some(&Scope::Module)
                    }
                };
                if !at_module_scope {
                    self.error_with_note(
                        line,
                        "an ON ERROR handler must be at module level".to_string(),
                        "the handler is entered after the error unwinds out of every procedure"
                            .to_string(),
                    );
                }
            }
            StmtKind::Locate { row, col, extra } => {
                for e in row.iter().chain(col.iter()).chain(extra.iter()) {
                    self.check_numeric_operand(e, scope, line, "LOCATE");
                }
            }
            StmtKind::Cls(Some(mode)) => {
                self.check_numeric_operand(mode, scope, line, "CLS");
            }
            StmtKind::Clear(args) => {
                if let Scope::Proc(name) = scope {
                    self.error(
                        line,
                        format!("CLEAR is only allowed at module level, not inside '{name}'"),
                    );
                }
                for e in args {
                    self.check_numeric_operand(e, scope, line, "CLEAR");
                }
            }
            StmtKind::Color { fg, bg } => {
                for e in fg.iter().chain(bg.iter()) {
                    self.check_numeric_operand(e, scope, line, "COLOR");
                }
            }
            StmtKind::Randomize(seed) => {
                for e in seed.iter() {
                    self.check_numeric_operand(e, scope, line, "RANDOMIZE");
                }
            }
            StmtKind::Kill(p)
            | StmtKind::Mkdir(p)
            | StmtKind::Rmdir(p)
            | StmtKind::Chdir(p)
            | StmtKind::Environ(p) => {
                let what = match &stmt.kind {
                    StmtKind::Kill(_) => "KILL",
                    StmtKind::Mkdir(_) => "MKDIR",
                    StmtKind::Rmdir(_) => "RMDIR",
                    StmtKind::Chdir(_) => "CHDIR",
                    _ => "ENVIRON",
                };
                self.check_expr(p, scope, line);
                self.reject_record_value(p, scope, line);
                if self.expr_is_string(p, scope) == Some(false) {
                    self.error(line, format!("{} needs a string argument", what));
                }
            }
            StmtKind::Name { old, new } => {
                for e in [old, new] {
                    self.check_expr(e, scope, line);
                    self.reject_record_value(e, scope, line);
                    if self.expr_is_string(e, scope) == Some(false) {
                        self.error(line, "NAME ... AS ... needs string filenames");
                    }
                }
            }
            StmtKind::Shell(Some(e)) => {
                self.check_expr(e, scope, line);
                self.reject_record_value(e, scope, line);
                if self.expr_is_string(e, scope) == Some(false) {
                    self.error(line, "SHELL needs a string command");
                }
            }
            StmtKind::Sleep(Some(e)) => {
                self.check_numeric_operand(e, scope, line, "SLEEP");
            }
            StmtKind::MidAssign {
                target,
                start,
                len,
                value,
            } => {
                self.check_lvalue(target, scope, line);
                self.reject_const_lvalue(target, line, "MID$");
                if self.expr_is_string(&lvalue_as_expr(target), scope) == Some(false) {
                    self.error(
                        line,
                        format!(
                            "MID$ target '{}' must be a string variable",
                            lvalue_text(target)
                        ),
                    );
                }
                self.check_expr(start, scope, line);
                self.reject_record_value(start, scope, line);
                self.require_numeric(start, scope, line, "MID$ start position");
                if let Some(len) = len {
                    self.check_expr(len, scope, line);
                    self.reject_record_value(len, scope, line);
                    self.require_numeric(len, scope, line, "MID$ length");
                }
                self.check_expr(value, scope, line);
                self.reject_record_value(value, scope, line);
                if self.expr_is_string(value, scope) == Some(false) {
                    self.error(line, "MID$ replacement must be a string");
                }
            }
            StmtKind::Erase(names) => {
                for name in names {
                    if self.symbols.lookup_array(scope, name).is_none() {
                        self.error(
                            line,
                            format!("ERASE needs an array, and '{name}' is not a declared array"),
                        );
                    }
                }
            }
            _ => {}
        }
    }

    /// Report a mismatched argument type for a builtin, if there is one.
    ///
    /// Codegen coerces builtin arguments without checking, so a string passed
    /// where a number belongs used to abort the compiler.
    pub(super) fn builtin_arg_type_error(
        &self,
        name: &str,
        args: &[Expr],
        scope: &Scope,
    ) -> Option<String> {
        // LBOUND and UBOUND take an array *name*, whose element type says
        // nothing about the call -- `LBOUND(N$)` used to be rejected for
        // passing a string.
        if let ("LBOUND" | "UBOUND", Some(first)) = (name, args.first()) {
            let Expr::Variable(arr) = first else {
                return Some(format!("argument 1 of '{}' must be an array name", name));
            };
            let Some(info) = self.symbols.lookup_array(scope, normalized(arr)) else {
                return Some(format!("'{}' is not a declared array", arr));
            };
            let rank = info.rank;

            let dim = args.get(1)?;
            if self.expr_is_string(dim, scope) == Some(true) {
                return Some(format!("argument 2 of '{}' must be numeric", name));
            }
            // A constant dimension is checked here; a computed one is checked
            // at run time, where reading past the descriptor used to return
            // whatever happened to follow it.
            if let Some(Literal::Integer(n) | Literal::Long(n)) = self.const_eval(dim)
                && (n < 1 || n as usize > rank)
            {
                return Some(format!(
                    "'{}' has {} dimension{}, so dimension {} does not exist",
                    arr,
                    rank,
                    if rank == 1 { "" } else { "s" },
                    n
                ));
            }
            return None;
        }

        // LEN accepts any string expression, any TYPE record, or any numeric
        // variable/array element/field (returning its packed byte size).
        if name == "LEN" {
            let arg = args.first()?;
            if self.expr_is_string(arg, scope) == Some(true)
                || self.record_type_of(arg, scope).is_some()
            {
                return None;
            }
            let is_var = matches!(
                arg,
                Expr::Variable(_) | Expr::ArrayAccess { .. } | Expr::Field { .. }
            ) || matches!(
                arg,
                Expr::FnCall { name: n, args: a }
                    if !a.is_empty()
                        && self.symbols.lookup_array(scope, &n.to_uppercase()).is_some()
            );
            if is_var {
                return None;
            }
            return Some("argument 1 of 'LEN' must be a string or variable".to_string());
        }

        // FRE takes either: `FRE("")` is GW-BASIC's usual spelling, and the
        // argument only chooses which figure to report. Codegen evaluates it
        // and answers the same plausible number for both.
        if name == "FRE" {
            return None;
        }

        // Which arguments must be strings; every other one must be numeric.
        let string_args: &[usize] = match name {
            "LEN" | "ASC" | "VAL" | "LTRIM$" | "RTRIM$" | "UCASE$" | "LCASE$" | "ENVIRON$" => &[0],
            "LEFT$" | "RIGHT$" | "MID$" => &[0],
            // The CV* family decodes the bytes MK*$ produced.
            "CVI" | "CVL" | "CVS" | "CVD" => &[0],
            // INSTR is either (haystack, needle) or (start, haystack, needle).
            "INSTR" if args.len() == 2 => &[0, 1],
            "INSTR" => &[1, 2],
            // STRING$ takes a count and either a code or a string.
            "STRING$" => &[],
            _ => &[],
        };
        // Builtins that take no string argument at all.
        let all_numeric = !matches!(
            name,
            "LEN"
                | "ASC"
                | "VAL"
                | "LEFT$"
                | "RIGHT$"
                | "MID$"
                | "INSTR"
                | "LTRIM$"
                | "RTRIM$"
                | "UCASE$"
                | "LCASE$"
                | "STRING$"
                | "LBOUND"
                | "UBOUND"
                | "CVI"
                | "CVL"
                | "CVS"
                | "CVD"
                | "ENVIRON$"
        );

        for (i, arg) in args.iter().enumerate() {
            let is_string = self.expr_is_string(arg, scope)?;
            let want_string = string_args.contains(&i);
            if all_numeric && is_string {
                return Some(format!("'{}' takes a numeric argument", name));
            }
            if !all_numeric && is_string != want_string && !(name == "STRING$" && i == 1) {
                return Some(format!(
                    "argument {} of '{}' must be {}",
                    i + 1,
                    name,
                    if want_string { "a string" } else { "numeric" }
                ));
            }
        }
        None
    }

    /// Reject a whole record where a scalar value is required.
    ///
    /// A record is legitimate as an assignment source or a record argument, so
    /// this is applied only at the sites that consume a value: PRINT items,
    /// operands, conditions, subscripts and loop bounds.
    pub(super) fn reject_record_value(&mut self, e: &Expr, scope: &Scope, line: u32) {
        let name = match e {
            Expr::Variable(n) => n.clone(),
            Expr::Field { .. } => match flatten_field_path_kind(e) {
                Some((base, is_array, fields)) => {
                    // Resolve the path; only a record-typed result is a problem.
                    let mut ty = match if is_array {
                        self.symbols.typed_array(scope, &base)
                    } else {
                        self.symbols.typed_var(scope, &base)
                    } {
                        Some(t) => t.clone(),
                        None => return,
                    };
                    for f in &fields {
                        let TypeRef::Record(rec) = &ty else { return };
                        let Some(info) = self.symbols.records.get(normalized(rec)) else {
                            return;
                        };
                        match info.field(f) {
                            Some(fi) => ty = fi.ty.clone(),
                            None => return,
                        }
                    }
                    if let TypeRef::Record(r) = ty {
                        self.error(
                            line,
                            format!("a whole {} record has no value; use one of its fields", r),
                        );
                    }
                    return;
                }
                None => return,
            },
            _ => return,
        };
        if let Some(TypeRef::Record(r)) = self.symbols.typed_var(scope, &name) {
            let r = r.clone();
            self.error(
                line,
                format!("a whole {} record has no value; use one of its fields", r),
            );
        }
    }

    /// Require an expression to be numeric.
    pub(super) fn require_numeric(&mut self, e: &Expr, scope: &Scope, line: u32, what: &str) {
        if self.expr_is_string(e, scope) == Some(true) {
            self.error(line, format!("{} must be numeric, not a string", what));
        }
        self.reject_record_value(e, scope, line);
    }

    /// Check an assignment or input target.
    ///
    /// Rebuilds the access as an expression so the array, subscript and field
    /// checks that already exist do the work, then refuses a whole record --
    /// which has no value to read into any more than it has one to print.
    pub(super) fn check_lvalue(&mut self, target: &LValue, scope: &Scope, line: u32) {
        let e = lvalue_as_expr(target);
        self.check_expr(&e, scope, line);
        self.reject_record_value(&e, scope, line);
    }

    /// Refuse a statement that stores into a CONST, named `by` in the message.
    ///
    /// A CONST is replaced by its value wherever it is read, so a store into
    /// one compiled and went nowhere: `CONST MAX = 100: MAX = 5: PRINT MAX`
    /// printed 100. QuickBASIC refuses every such store ("Duplicate
    /// definition"), and so does this.
    pub(super) fn reject_const_target(&mut self, name: &str, line: u32, by: &str) {
        if self.symbols.consts.contains_key(&name.to_uppercase()) {
            self.error(
                line,
                format!("'{}' is a CONST and cannot be changed by {}", name, by),
            );
        }
    }

    /// [`Self::reject_const_target`] for a target that may be an array
    /// element or a record field, neither of which is the CONST itself.
    pub(super) fn reject_const_lvalue(&mut self, target: &LValue, line: u32, by: &str) {
        if target.indices.is_none() && target.fields.is_empty() {
            self.reject_const_target(&target.name, line, by);
        }
    }

    /// A file number must be numeric, and within the runtime's handle table.
    ///
    /// The table holds slots 1-15; slot 0 is the console. Nothing checked the
    /// index, so a constant outside that range indexed off the end of the
    /// table at run time. A non-constant is checked by codegen instead.
    pub(super) fn check_file_num(&mut self, e: &Expr, scope: &Scope, line: u32) {
        self.check_expr(e, scope, line);
        self.check_file_num_value(e, scope, line);
    }

    /// The range half of [`Self::check_file_num`], for a caller that has
    /// already walked the expression. Walking it twice reports anything wrong
    /// inside it twice.
    pub(super) fn check_file_num_value(&mut self, e: &Expr, scope: &Scope, line: u32) {
        self.require_numeric(e, scope, line, "a file number");
        if let Some(n) = self
            .const_eval(e)
            .and_then(|l| l.as_f64())
            .map(|f| f.round_ties_even() as i64)
            && !(1..=MAX_FILE_NUM).contains(&n)
        {
            self.error(
                line,
                format!("file number {} is not between 1 and {}", n, MAX_FILE_NUM),
            );
        }
    }

    /// Check a branch target exists, and is in the scope branching to it.
    pub(super) fn check_target(
        &mut self,
        target: &GotoTarget,
        scope: &Scope,
        line: u32,
        what: &str,
    ) {
        let (found, shown) = match target {
            GotoTarget::Line(n) => (self.symbols.lines.get(n).cloned(), format!("line {}", n)),
            GotoTarget::Label(name) => (
                self.symbols.labels.get(name).cloned(),
                format!("'{}'", name),
            ),
        };
        match found {
            Some(at) if &at == scope => {}
            Some(at) => {
                let place = |s: &Scope| match s {
                    Scope::Module => "module-level code".to_string(),
                    Scope::Proc(p) => format!("'{}'", p),
                };
                self.error_with_note(
                    line,
                    format!("{} target {} is in another scope", what, shown),
                    format!(
                        "it is in {}, and this is in {}; a branch cannot leave a SUB or FUNCTION",
                        place(&at),
                        place(scope)
                    ),
                );
            }
            None => match target {
                GotoTarget::Line(n) => {
                    self.error(line, format!("{} target line {} does not exist", what, n));
                }
                GotoTarget::Label(name) => {
                    let known: Vec<&str> = self.symbols.labels.keys().map(|s| s.as_str()).collect();
                    match closest(name, &known) {
                        Some(sug) => self.error_with_note(
                            line,
                            format!("{} target '{}' is not defined", what, name),
                            format!("did you mean '{}'?", sug),
                        ),
                        None => {
                            self.error(line, format!("{} target '{}' is not defined", what, name))
                        }
                    }
                }
            },
        }
    }

    /// Check a RESTORE target exists. It names a place in the DATA, which is
    /// one list for the whole program, so it may be in any scope.
    pub(super) fn check_restore_target(&mut self, target: &GotoTarget, line: u32) {
        let exists = match target {
            GotoTarget::Line(n) => self.symbols.lines.contains_key(n),
            GotoTarget::Label(name) => self.symbols.labels.contains_key(name),
        };
        if !exists {
            self.check_target(target, &Scope::Module, line, "RESTORE");
        }
    }

    /// Check a call, either as a statement (`is_stmt`) or in an expression.
    pub(super) fn check_call(
        &mut self,
        name: &str,
        args: &[Expr],
        scope: &Scope,
        line: u32,
        is_stmt: bool,
    ) {
        let upper = name.to_uppercase();
        // An argument for an array parameter names a whole array, `A()`, and
        // is checked as one below rather than as an element reference.
        let array_params: Vec<bool> = self
            .symbols
            .procs
            .get(&upper)
            .map(|p| p.params.iter().map(|q| q.array).collect())
            .unwrap_or_default();
        for (i, a) in args.iter().enumerate() {
            if array_params.get(i) != Some(&true) {
                self.check_expr(a, scope, line);
            }
        }

        // An array indexed in an expression parses as a call when the DIM was
        // not seen first, so resolve against arrays before reporting.
        if self.symbols.lookup_array(scope, &upper).is_some() {
            self.check_array_use(&upper, args.len(), scope, line);
            return;
        }

        if let Some(proc) = self.symbols.procs.get(&upper) {
            // Each argument must match its parameter's type class. Collected
            // first so that reporting can borrow self mutably.
            let param_strings: Vec<bool> = proc
                .params
                .iter()
                .map(|p| match &p.ty {
                    Some(t) => matches!(t, TypeRef::FixedString(_)),
                    None => p.name.ends_with('$'),
                })
                .collect();
            let (expected, is_function) = (proc.params.len(), proc.is_function);
            // An array parameter takes an array, written `A()` or `A`, with
            // the dimensions the procedure uses it with.
            let param_arrays: Vec<Option<(String, String)>> = proc
                .params
                .iter()
                .map(|p| p.array.then(|| (p.name.clone(), name.to_uppercase())))
                .collect();
            // A by-reference parameter given a variable shares that variable,
            // so the two must be the same type -- QuickBASIC's "Parameter type
            // mismatch". Anything else is evaluated into a temporary.
            let param_types: Vec<Option<DataType>> = proc
                .params
                .iter()
                .map(|p| {
                    (!p.byval && !p.array && !matches!(p.ty, Some(TypeRef::Record(_)))).then(|| {
                        match &p.ty {
                            Some(t) => DataType::from_type_ref(t),
                            None => DataType::from_suffix(&p.name),
                        }
                    })
                })
                .collect();

            // A record parameter takes the address of the caller's variable,
            // so the argument has to be a record lvalue of the same type --
            // anything else would hand the callee a value to dereference.
            let param_records: Vec<Option<String>> = proc
                .params
                .iter()
                .map(|p| match &p.ty {
                    Some(TypeRef::Record(r)) => Some(r.to_uppercase()),
                    _ => None,
                })
                .collect();

            for (i, arg) in args.iter().enumerate() {
                let Some(Some(want)) = param_records.get(i) else {
                    continue;
                };
                match self.record_type_of(arg, scope) {
                    Some(TypeRef::Record(got)) if got.to_uppercase() == *want => {}
                    Some(TypeRef::Record(got)) => self.error(
                        line,
                        format!(
                            "argument {} of '{}' is TYPE {}, but a TYPE {} value was given",
                            i + 1,
                            name,
                            want,
                            got
                        ),
                    ),
                    _ => self.error_with_note(
                        line,
                        format!("argument {} of '{}' must be TYPE {}", i + 1, name, want),
                        "pass a variable declared with DIM ... AS, or one of its record fields"
                            .to_string(),
                    ),
                }
            }

            for (i, arg) in args.iter().enumerate() {
                if let Some(Some((pname, pproc))) = param_arrays.get(i) {
                    self.check_array_argument(arg, pname, pproc, scope, line, i + 1, name);
                    continue;
                }
                if let Some(Some(want)) = param_types.get(i)
                    && let Some(got) = self.lvalue_type(arg, scope)
                    && got != *want
                {
                    self.error_with_note(
                        line,
                        format!(
                            "argument {} of '{}' is passed by reference, so it must be {}, not {}",
                            i + 1,
                            name,
                            type_name(*want),
                            type_name(got)
                        ),
                        "pass an expression instead -- CINT(X), X + 0 -- or declare the parameter BYVAL"
                            .to_string(),
                    );
                }
            }

            for (i, arg) in args.iter().enumerate() {
                if matches!(param_records.get(i), Some(Some(_)))
                    || matches!(param_arrays.get(i), Some(Some(_)))
                {
                    continue;
                }
                let Some(want_string) = param_strings.get(i).copied() else {
                    break;
                };
                if let Some(is_string) = self.expr_is_string(arg, scope)
                    && is_string != want_string
                {
                    let (got, wanted) = if is_string {
                        ("string", "numeric")
                    } else {
                        ("numeric", "string")
                    };
                    self.error(
                        line,
                        format!(
                            "argument {} of '{}' is {}, but a {} value was given",
                            i + 1,
                            name,
                            wanted,
                            got
                        ),
                    );
                }
            }

            if is_stmt && is_function {
                self.error(
                    line,
                    format!(
                        "'{}' is a FUNCTION; its result cannot be discarded by calling it as a statement",
                        name
                    ),
                );
            } else if !is_stmt && !is_function {
                self.error(
                    line,
                    format!(
                        "'{}' is a SUB and has no value to use in an expression",
                        name
                    ),
                );
            }
            if expected != args.len() {
                self.error(
                    line,
                    format!(
                        "'{}' expects {} argument{}, but {} {} given",
                        name,
                        expected,
                        if expected == 1 { "" } else { "s" },
                        args.len(),
                        if args.len() == 1 { "was" } else { "were" }
                    ),
                );
            }
            return;
        }

        if let Some((_, min, max)) = builtin(&upper) {
            if is_stmt {
                self.error(
                    line,
                    format!("'{}' is a function and cannot be used as a statement", name),
                );
            } else if let Some(bad) = self.builtin_arg_type_error(&upper, args, scope) {
                self.error(line, bad);
            } else if args.len() < *min || args.len() > *max {
                let expected = if min == max {
                    format!("{} argument{}", min, if *min == 1 { "" } else { "s" })
                } else {
                    format!("{} to {} arguments", min, max)
                };
                self.error(
                    line,
                    format!(
                        "'{}' expects {}, but {} {} given",
                        name,
                        expected,
                        args.len(),
                        if args.len() == 1 { "was" } else { "were" }
                    ),
                );
            } else if matches!(upper.as_str(), "EOF" | "LOF" | "LOC" | "SEEK") {
                // check_expr has already walked the argument on the way here.
                self.check_file_num_value(&args[0], scope, line);
            }
            return;
        }

        // A GW-BASIC name this compiler knows but does not provide is worth
        // saying so about, rather than offering a spelling suggestion for a
        // word that is spelled perfectly well.
        if let Some(why) = unsupported_reason(&upper) {
            self.error_with_note(
                line,
                format!("'{}' is not supported", name.to_uppercase()),
                why.to_string(),
            );
            return;
        }

        // In an expression, `NAME(...)` that is neither a procedure nor a
        // builtin is an array -- created by this use if no DIM declares it,
        // as GW-BASIC does.
        if !is_stmt && !args.is_empty() {
            self.check_array_use(&upper, args.len(), scope, line);
            return;
        }

        let what = if is_stmt {
            "subroutine"
        } else if args.is_empty() {
            "function"
        } else {
            "function or array"
        };
        let mut known: Vec<&str> = self.symbols.procs.keys().map(|s| s.as_str()).collect();
        known.extend(BUILTINS.iter().map(|(n, _, _)| *n));
        known.extend(STATEMENT_KEYWORDS);
        match closest(&upper, &known) {
            Some(sug) => self.error_with_note(
                line,
                format!("unknown {} '{}'", what, name),
                format!("did you mean '{}'?", sug),
            ),
            None => self.error(line, format!("unknown {} '{}'", what, name)),
        }
    }

    /// A DECLARE must match the procedure it declares: the same kind, the
    /// same parameters -- each of the same type, passing and arrayness -- and
    /// the same result type.
    pub(super) fn check_declare(
        &mut self,
        name: &str,
        is_function: bool,
        params: &[Param],
        ret_ty: Option<&TypeRef>,
        scope: &Scope,
        line: u32,
    ) {
        self.check_variable_length_strings(name, params, ret_ty, line);
        if scope != &Scope::Module {
            self.error(line, "DECLARE belongs at module level");
            return;
        }
        let Some(proc) = self.symbols.procs.get(&name.to_uppercase()) else {
            self.error(line, format!("'{}' is declared but never defined", name));
            return;
        };
        let def_line = proc.line;
        let mut problems = Vec::new();
        if proc.is_function != is_function {
            problems.push(format!(
                "it is defined as a {}",
                if proc.is_function { "FUNCTION" } else { "SUB" }
            ));
        }
        if proc.params.len() != params.len() {
            problems.push(format!(
                "it is defined with {} parameter{}",
                proc.params.len(),
                if proc.params.len() == 1 { "" } else { "s" }
            ));
        } else {
            let ty = |p: &Param| match &p.ty {
                Some(t) => DataType::from_type_ref(t),
                None => DataType::from_suffix(&p.name),
            };
            for (i, (d, p)) in params.iter().zip(&proc.params).enumerate() {
                if ty(d) != ty(p) || d.byval != p.byval || d.array != p.array {
                    problems.push(format!("parameter {} differs from its definition", i + 1));
                }
            }
        }
        let declared = ret_ty.map(DataType::from_type_ref);
        let defined = proc.ret_ty.as_ref().map(DataType::from_type_ref);
        if is_function && proc.is_function && declared.is_some() && declared != defined {
            problems.push("its result type differs".to_string());
        }
        for p in problems {
            self.error_with_note(
                line,
                format!("DECLARE of '{}' does not match: {}", name, p),
                format!("'{}' is defined on line {}", name, def_line),
            );
        }
    }

    /// Refuse a fixed-length string as a parameter or a FUNCTION result.
    ///
    /// QuickBASIC requires both to be variable-length. The parameter was
    /// accepted and its width ignored -- the callee saw whatever length the
    /// caller passed -- and the result failed later, as a type mismatch on
    /// the assignment to the FUNCTION's name, which named the wrong line.
    pub(super) fn check_variable_length_strings(
        &mut self,
        name: &str,
        params: &[Param],
        ret_ty: Option<&TypeRef>,
        line: u32,
    ) {
        for p in params {
            if let Some(TypeRef::FixedString(n @ 1..)) = p.ty {
                self.error_with_note(
                    line,
                    format!(
                        "parameter '{}' of '{}' is declared AS STRING * {}, but a parameter must be a variable-length string",
                        p.name, name, n
                    ),
                    format!("declare it {} AS STRING", p.name),
                );
            }
        }
        if let Some(TypeRef::FixedString(n @ 1..)) = ret_ty {
            self.error_with_note(
                line,
                format!(
                    "the result of '{}' is declared AS STRING * {}, but a FUNCTION's result must be a variable-length string",
                    name, n
                ),
                "declare it AS STRING".to_string(),
            );
        }
    }

    /// The type of `arg` when it is a variable, array element or field --
    /// something a by-reference parameter would share -- or None for any
    /// other expression.
    /// The type an array's elements hold: its `AS` clause or its name's suffix.
    /// None for an array of records.
    pub(super) fn declared_array_type(&self, name: &str, scope: &Scope) -> Option<DataType> {
        match self.symbols.typed_array(scope, name) {
            Some(TypeRef::Record(_)) => None,
            Some(t) => Some(DataType::from_type_ref(t)),
            None => Some(DataType::from_suffix(name)),
        }
    }

    pub(super) fn lvalue_type(&self, arg: &Expr, scope: &Scope) -> Option<DataType> {
        match arg {
            Expr::Variable(n) => {
                // A FUNCTION's name is a call, evaluated into a temporary as
                // codegen's `lvalue_addr` does.
                if self.symbols.consts.contains_key(normalized(n))
                    || is_zero_arg_builtin(n)
                    || self.symbols.procs.contains_key(&n.to_uppercase())
                {
                    return None;
                }
                Some(match self.symbols.typed_var(scope, n) {
                    Some(TypeRef::Record(_)) => return None,
                    Some(t) => DataType::from_type_ref(t),
                    None => DataType::from_suffix(n),
                })
            }
            Expr::ArrayAccess { name, .. } => self.declared_array_type(name, scope),
            Expr::FnCall { name, args }
                if !args.is_empty()
                    && self
                        .symbols
                        .lookup_array(scope, &name.to_uppercase())
                        .is_some() =>
            {
                self.declared_array_type(name, scope)
            }
            _ => None,
        }
    }

    /// Check an argument for array parameter `pname` of `proc`: it must name
    /// an array, as `A()` or `A`, used with the same number of dimensions.
    #[allow(clippy::too_many_arguments)]
    pub(super) fn check_array_argument(
        &mut self,
        arg: &Expr,
        pname: &str,
        proc: &str,
        scope: &Scope,
        line: u32,
        position: usize,
        callee: &str,
    ) {
        let given = match arg {
            Expr::Variable(n) => Some(n.to_uppercase()),
            Expr::FnCall { name, args }
            | Expr::ArrayAccess {
                name,
                indices: args,
            } if args.is_empty() => Some(name.to_uppercase()),
            _ => None,
        };
        let Some(arr) = given else {
            self.error(
                line,
                format!(
                    "argument {} of '{}' must be an array, written {}()",
                    position, callee, pname
                ),
            );
            return;
        };
        // An array argument the caller never declared is created, as a use
        // of it would be.
        let want = self
            .symbols
            .arrays
            .get(&(Scope::Proc(proc.to_string()), pname.to_uppercase()))
            .map(|a| a.rank);
        if self.symbols.lookup_array(scope, &arr).is_none() {
            self.check_array_use(&arr, want.unwrap_or(1), scope, line);
        }
        let got = self.symbols.lookup_array(scope, &arr).map(|a| a.rank);
        let actual_ty = self.array_elem_type_ref(scope, &arr);
        let param_ty = self.array_elem_type_ref(&Scope::Proc(proc.to_string()), pname);
        if !same_type_ref(&actual_ty, &param_ty) {
            self.error(
                line,
                format!(
                    "argument {} of '{}' is an array of the wrong type for {}()",
                    position, callee, pname
                ),
            );
        }
        let checkable = !self
            .unranked_array_params
            .contains(&(proc.to_string(), pname.to_uppercase()));
        if checkable
            && let (Some(want), Some(got)) = (want, got)
            && want != got
        {
            self.error(
                line,
                format!(
                    "argument {} of '{}' has {} dimension{}, but {}() is used with {}",
                    position,
                    callee,
                    got,
                    if got == 1 { "" } else { "s" },
                    pname,
                    want
                ),
            );
        }
    }

    /// Element type of an array (its `AS` type if declared, else its suffix).
    pub(super) fn array_elem_type_ref(&self, scope: &Scope, name: &str) -> TypeRef {
        match self.symbols.typed_array(scope, name) {
            Some(t) => t.clone(),
            None => suffix_type(name),
        }
    }

    /// Check an array is declared and indexed with the right number of
    /// subscripts.
    pub(super) fn check_array_use(&mut self, name: &str, given: usize, scope: &Scope, line: u32) {
        let upper = name.to_uppercase();
        match self.symbols.lookup_array(scope, &upper) {
            Some(info) => {
                if info.rank != given {
                    let (rank, decl_line, implicit) = (info.rank, info.line, info.implicit);
                    self.error_with_note(
                        line,
                        format!(
                            "array '{}' has {} dimension{}, but {} subscript{} given",
                            name,
                            rank,
                            if rank == 1 { "" } else { "s" },
                            given,
                            if given == 1 { " was" } else { "s were" }
                        ),
                        if implicit {
                            format!(
                                "'{}' was created by its first use, on line {}",
                                name, decl_line
                            )
                        } else {
                            format!("'{}' is declared on line {}", name, decl_line)
                        },
                    );
                }
            }
            // An array no DIM declares is created by its first use, with as
            // many dimensions as that use has subscripts, each 0 (or the
            // OPTION BASE) to 10 -- GW-BASIC's rule. It belongs to the scope
            // that uses it. This used to be refused.
            //
            // So a mistyped function -- SQRT(4) -- is quietly an array, as it
            // is in GW-BASIC. A name close to a function or procedure is worth
            // a warning, though not a refusal.
            None => {
                let mut known: Vec<&str> = self.symbols.procs.keys().map(|s| s.as_str()).collect();
                known.extend(BUILTINS.iter().map(|(n, _, _)| *n));
                // Short names are left alone: any one-letter array is "close"
                // to any one-letter procedure.
                if upper.trim_end_matches(['$', '%', '&', '!', '#']).len() >= 3
                    && let Some(sug) = closest(&upper, &known).map(str::to_string)
                {
                    self.warning_with_note(
                        line,
                        format!(
                            "'{}' is not a function, so it is an array, created by this use",
                            name
                        ),
                        format!("did you mean '{}'?", sug),
                    );
                }
                self.symbols.arrays.insert(
                    (scope.clone(), upper),
                    ArrayInfo {
                        rank: given,
                        line,
                        has_lower: false,
                        implicit: true,
                    },
                );
            }
        }
    }

    /// Reject assigning a string to a numeric variable or vice versa. These
    /// used to reach codegen and abort it with a panic.
    ///
    /// The caller says whether the target is a string, since a suffix is not
    /// the only way to be one: `DIM S AS STRING`, and a FUNCTION declared
    /// `AS STRING` whose result is assigned to its name.
    pub(super) fn check_assign_types(
        &mut self,
        name: &str,
        target_is_string: bool,
        value: &Expr,
        scope: &Scope,
        line: u32,
    ) {
        if let Some(value_is_string) = self.expr_is_string(value, scope)
            && target_is_string != value_is_string
        {
            let (from, to) = if value_is_string {
                ("string", "numeric")
            } else {
                ("numeric", "string")
            };
            self.error(
                line,
                format!(
                    "type mismatch: cannot assign {} value to {} variable '{}'",
                    from, to, name
                ),
            );
        }
    }

    /// Check an expression a statement will use as a number.
    ///
    /// Two jobs, and both were missing for every statement that takes a bare
    /// numeric operand. Without `check_expr` the operand's names are never
    /// resolved, so `LOCATE NoSuchFn(1), 1` reached the codegen line that
    /// says "sema checked the array is declared" -- it had not -- and panicked.
    /// Without the string test, `LOCATE A$, 1` reached the implicit-conversion
    /// panic instead. A builtin's arguments were always checked (`SQR(A$)`
    /// says so properly); a statement's were not.
    pub(super) fn check_numeric_operand(
        &mut self,
        expr: &Expr,
        scope: &Scope,
        line: u32,
        what: &str,
    ) {
        self.check_expr(expr, scope, line);
        if self.expr_is_string(expr, scope) == Some(true) {
            self.error(line, format!("{} needs a number, not a string", what));
        }
    }
}
