//! Expression checking and type inference

// Copyright (c) 2025-2026 Jeff Garzik
// SPDX-License-Identifier: MIT

use super::*;

impl Analyzer {
    pub(super) fn check_expr(&mut self, expr: &Expr, scope: &Scope, line: u32) {
        match expr {
            Expr::Literal(_) => {}
            // An unrecognised name is normally just a new variable, which is
            // what makes an unimplemented GW-BASIC name so dangerous here: it
            // would read as an empty string or a zero forever. Naming it is the
            // whole point of the check.
            Expr::Variable(name) => {
                if let Some(why) = unsupported_reason(name) {
                    self.error_with_note(
                        line,
                        format!("'{}' is not supported", name.to_uppercase()),
                        why.to_string(),
                    );
                }
            }
            Expr::ArrayAccess { name, indices } => {
                self.check_array_use(name, indices.len(), scope, line);
                for i in indices {
                    self.check_expr(i, scope, line);
                    self.require_numeric(i, scope, line, "an array subscript");
                }
            }
            Expr::Unary { operand, .. } => {
                self.check_expr(operand, scope, line);
                self.reject_record_value(operand, scope, line);
                self.require_numeric(operand, scope, line, "a unary operator");
            }
            // A value, so not a whole record.
            Expr::Paren(inner) => {
                self.check_expr(inner, scope, line);
                self.reject_record_value(inner, scope, line);
            }
            Expr::Binary { op, left, right } => {
                self.check_expr(left, scope, line);
                self.check_expr(right, scope, line);
                self.reject_record_value(left, scope, line);
                self.reject_record_value(right, scope, line);
                self.check_binary_types(*op, left, right, scope, line);
            }
            Expr::FnCall { name, args } => {
                self.check_call(name, args, scope, line, false);
            }
            Expr::Field { .. } => {
                self.check_field_path(expr, scope, line);
            }
        }
    }

    /// The record type an expression denotes, or None when it denotes no
    /// record at all.
    ///
    /// Unlike [`Self::check_field_path`] this reports nothing; it is used to
    /// decide whether an argument can be passed where a record is expected.
    pub(super) fn record_type_of(&self, expr: &Expr, scope: &Scope) -> Option<TypeRef> {
        let (name, is_array, fields) = flatten_field_path_kind(expr)?;
        let mut ty = if is_array {
            self.symbols.typed_array(scope, &name).cloned()?
        } else {
            self.symbols.typed_var(scope, &name).cloned()?
        };
        for field in &fields {
            let TypeRef::Record(rec) = &ty else {
                return None;
            };
            ty = self
                .symbols
                .records
                .get(normalized(rec))?
                .field(field)?
                .ty
                .clone();
        }
        matches!(ty, TypeRef::Record(_)).then_some(ty)
    }

    /// Check that a field path names real fields of a real record type.
    ///
    /// Returns the field's type when the path resolves.
    pub(super) fn check_field_path(
        &mut self,
        expr: &Expr,
        scope: &Scope,
        line: u32,
    ) -> Option<TypeRef> {
        // Check subscripts on any indexed base (`arr(i).field`) first.
        let mut base = expr;
        while let Expr::Field { base: inner, .. } = base {
            base = inner;
        }
        if let Expr::ArrayAccess { name, indices }
        | Expr::FnCall {
            name,
            args: indices,
        } = base
        {
            self.check_array_use(name, indices.len(), scope, line);
            for i in indices {
                self.check_expr(i, scope, line);
                self.reject_record_value(i, scope, line);
                self.require_numeric(i, scope, line, "an array subscript");
            }
        }
        let (name, is_array, fields) = flatten_field_path_kind(expr)?;
        let declared = if is_array {
            self.symbols.typed_array(scope, &name).cloned()
        } else {
            self.symbols.typed_var(scope, &name).cloned()
        };
        let Some(mut ty) = declared else {
            self.error_with_note(
                line,
                format!("'{}' is not a record variable", name),
                format!("declare it with DIM {} AS <type>", name),
            );
            return None;
        };
        for field in &fields {
            let TypeRef::Record(rec) = &ty else {
                self.error(
                    line,
                    format!("'{}' has no fields; it is not a record", name),
                );
                return None;
            };
            let info = self.symbols.records.get(normalized(rec))?;
            match info.field(field) {
                Some(f) => ty = f.ty.clone(),
                None => {
                    let known: Vec<&str> = info.fields.iter().map(|(n, _)| n.as_str()).collect();
                    match closest(normalized(field), &known) {
                        Some(sug) => self.error_with_note(
                            line,
                            format!("TYPE '{}' has no field '{}'", rec, field),
                            format!("did you mean '{}'?", sug),
                        ),
                        None => {
                            self.error(line, format!("TYPE '{}' has no field '{}'", rec, field))
                        }
                    }
                    return None;
                }
            }
        }
        Some(ty)
    }

    /// Reject mixing strings and numbers in an operator that cannot take them.
    pub(super) fn check_binary_types(
        &mut self,
        op: BinaryOp,
        left: &Expr,
        right: &Expr,
        scope: &Scope,
        line: u32,
    ) {
        let (l, r) = (
            self.expr_is_string(left, scope),
            self.expr_is_string(right, scope),
        );
        let (Some(l), Some(r)) = (l, r) else { return };

        let comparison = matches!(
            op,
            BinaryOp::Eq | BinaryOp::Ne | BinaryOp::Lt | BinaryOp::Gt | BinaryOp::Le | BinaryOp::Ge
        );

        if l != r {
            self.error(
                line,
                "type mismatch: cannot mix string and numeric operands".to_string(),
            );
            return;
        }

        // Both strings: only concatenation and comparison are defined.
        if l && !comparison && op != BinaryOp::Add {
            self.error(
                line,
                format!("operator {} cannot be applied to strings", op_name(op)),
            );
        }
    }

    /// Whether an expression yields a string, or `None` when unknown (an
    /// unresolved call, whose own diagnostic will already have been reported).
    pub(super) fn expr_is_string(&self, expr: &Expr, scope: &Scope) -> Option<bool> {
        match expr {
            Expr::Literal(Literal::String(_)) => Some(true),
            Expr::Literal(_) => Some(false),
            // A `$` suffix is the usual way to be a string, but not the only
            // one: `DIM S AS STRING * 4` says so with no suffix at all, and
            // without consulting that, `LEN(S)` and `S = "xy"` were both
            // rejected as numeric.
            Expr::Variable(name) => Some(self.scalar_is_string(name, scope)),
            Expr::ArrayAccess { name, .. } => Some(match self.symbols.typed_array(scope, name) {
                Some(t) => matches!(t, TypeRef::FixedString(_)),
                None => name.ends_with('$'),
            }),
            Expr::Unary { .. } => Some(false),
            Expr::Paren(inner) => self.expr_is_string(inner, scope),
            Expr::Binary { op, left, .. } => {
                if matches!(
                    op,
                    BinaryOp::Eq
                        | BinaryOp::Ne
                        | BinaryOp::Lt
                        | BinaryOp::Gt
                        | BinaryOp::Le
                        | BinaryOp::Ge
                ) {
                    Some(false) // comparisons yield -1/0
                } else {
                    self.expr_is_string(left, scope)
                }
            }
            Expr::Field { .. } => {
                let (name, is_array, fields) = flatten_field_path_kind(expr)?;
                let mut ty = if is_array {
                    self.symbols.typed_array(scope, &name).cloned()?
                } else {
                    self.symbols.typed_var(scope, &name).cloned()?
                };
                for field in &fields {
                    let TypeRef::Record(rec) = &ty else {
                        return None;
                    };
                    let info = self.symbols.records.get(normalized(rec))?;
                    ty = info.field(field)?.ty.clone();
                }
                Some(matches!(ty, TypeRef::FixedString(_)))
            }
            Expr::FnCall { name, .. } => {
                let upper = name.to_uppercase();
                if let Some(ty) = self.function_result(&upper) {
                    Some(matches!(ty, TypeRef::FixedString(_)))
                } else if self.symbols.lookup_array(scope, &upper).is_some() {
                    Some(match self.symbols.typed_array(scope, &upper) {
                        Some(t) => matches!(t, TypeRef::FixedString(_)),
                        None => upper.ends_with('$'),
                    })
                } else if self.symbols.procs.contains_key(&upper) || builtin(&upper).is_some() {
                    Some(upper.ends_with('$'))
                } else {
                    None
                }
            }
        }
    }

    /// The type of a SWAP operand, as codegen will store it, or None when it
    /// does not resolve (a bad field path, already reported elsewhere).
    ///
    /// An array element is typed by its array's AS clause, or its name's
    /// suffix.
    pub(super) fn swap_type(&self, target: &LValue, scope: &Scope) -> Option<TypeRef> {
        let declared = if target.indices.is_some() {
            self.symbols.typed_array(scope, &target.name)
        } else {
            self.symbols.typed_var(scope, &target.name)
        };
        let mut ty = match (&target.indices, declared) {
            (_, Some(t)) => t.clone(),
            (Some(_), _) => suffix_type(&target.name),
            (None, None) => match self.function_result(&target.name.to_uppercase()) {
                Some(t) => t.clone(),
                None => suffix_type(&target.name),
            },
        };
        for field in &target.fields {
            let TypeRef::Record(rec) = &ty else {
                return None;
            };
            ty = self
                .symbols
                .records
                .get(&rec.to_uppercase())?
                .field(field)?
                .ty
                .clone();
        }
        Some(ty)
    }

    /// Whether the scalar `name` holds a string.
    ///
    /// A `$` suffix says so, and so does a declaration without one: `DIM S AS
    /// STRING`, or a FUNCTION declared `AS STRING`, whose name is its result
    /// inside the body and a call outside it. Judging by the suffix alone
    /// refused `F = "x"` in `FUNCTION F AS STRING` as a type mismatch.
    pub(super) fn scalar_is_string(&self, name: &str, scope: &Scope) -> bool {
        match self.symbols.typed_var(scope, name) {
            Some(t) => matches!(t, TypeRef::FixedString(_)),
            None => match self.function_result(&name.to_uppercase()) {
                Some(t) => matches!(t, TypeRef::FixedString(_)),
                None => name.ends_with('$'),
            },
        }
    }

    /// The declared result type of the FUNCTION `upper`, when it has one.
    pub(super) fn function_result(&self, upper: &str) -> Option<&TypeRef> {
        self.symbols
            .procs
            .get(upper)
            .filter(|p| p.is_function)
            .and_then(|p| p.ret_ty.as_ref())
    }
}
