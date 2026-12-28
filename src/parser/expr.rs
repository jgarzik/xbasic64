//! Expression parsing (precedence climbing and field chains)

// Copyright (c) 2025-2026 Jeff Garzik
// SPDX-License-Identifier: MIT

use super::*;

/// Binary operator precedence levels (higher = tighter binding)
///
/// These are LANGREF's table read upside down -- it numbers 1 as tightest, this
/// numbers 1 as loosest -- and the table is GW-BASIC's and QuickBASIC's: each
/// logical operator has a level of its own, in the order NOT, AND, OR, XOR,
/// EQV, IMP, and `\` and MOD sit below `*` and `/`, each on its own. OR and
/// XOR used to share a level, as did all four multiplicative operators, so
/// `1 XOR 1 OR 1` gave 1 and `6 \ 2 * 3` gave 9.
///
/// Returns (precedence, BinaryOp) or None if not a binary operator
fn binary_op_info(token: &Token) -> Option<(u8, BinaryOp)> {
    match token {
        Token::Imp => Some((1, BinaryOp::Imp)),
        Token::Eqv => Some((2, BinaryOp::Eqv)),
        Token::Xor => Some((3, BinaryOp::Xor)),
        Token::Or => Some((4, BinaryOp::Or)),
        Token::And => Some((5, BinaryOp::And)),
        // 6 is NOT, a prefix operator; see `parse_prec_inner`.
        Token::Eq => Some((CMP_PREC, BinaryOp::Eq)),
        Token::Ne => Some((CMP_PREC, BinaryOp::Ne)),
        Token::Lt => Some((CMP_PREC, BinaryOp::Lt)),
        Token::Gt => Some((CMP_PREC, BinaryOp::Gt)),
        Token::Le => Some((CMP_PREC, BinaryOp::Le)),
        Token::Ge => Some((CMP_PREC, BinaryOp::Ge)),
        Token::Plus => Some((8, BinaryOp::Add)),
        Token::Minus => Some((8, BinaryOp::Sub)),
        Token::Mod => Some((9, BinaryOp::Mod)),
        Token::Backslash => Some((10, BinaryOp::IntDiv)),
        Token::Star => Some((11, BinaryOp::Mul)),
        Token::Slash => Some((11, BinaryOp::Div)),
        Token::Caret => Some((POWER_PREC, BinaryOp::Pow)),
        _ => None,
    }
}

/// Precedence of the comparison operators.
///
/// Named because `NOT` sits directly below it: `NOT` takes an operand at this
/// level, which is what makes `NOT A = B` group as `NOT (A = B)` while
/// `NOT A AND B` groups as `(NOT A) AND B`.
const CMP_PREC: u8 = 7;

/// Precedence of `^`, the tightest-binding binary operator.
const POWER_PREC: u8 = 12;

impl Parser {
    // Expression parsing with precedence climbing
    pub(super) fn parse_expression(&mut self) -> PResult<Expr> {
        self.parse_prec(1) // Start at lowest precedence
    }

    /// Precedence-climbing parser for binary expressions
    /// min_prec: minimum precedence level to parse at this level
    /// Consume a `.field.sub` chain, returning the names.
    ///
    /// The statement-level twin of [`Self::parse_field_chain`], which builds
    /// `Expr::Field` nodes instead. Assignment targets keep their path as a
    /// plain list of names inside an `LValue`, and three statement parsers
    /// spelled this loop out identically before it was hoisted here.
    pub(super) fn parse_field_path(&mut self) -> PResult<Vec<String>> {
        let mut fields = Vec::new();
        while matches!(self.peek(), Token::Dot) {
            self.advance();
            match self.advance() {
                Token::Ident(f) => fields.push(f),
                tok => {
                    return err(format!(
                        "Expected a field name after '.', got {}",
                        describe_token(&tok)
                    ));
                }
            }
        }
        Ok(fields)
    }

    /// Consume any `.field` chain following an expression.
    pub(super) fn parse_field_chain(&mut self, mut base: Expr) -> PResult<Expr> {
        while matches!(self.peek(), Token::Dot) {
            self.advance();
            match self.advance() {
                Token::Ident(field) => {
                    base = Expr::Field {
                        base: Box::new(base),
                        field,
                    }
                }
                tok => {
                    return err(format!(
                        "Expected a field name after '.', got {}",
                        describe_token(&tok)
                    ));
                }
            }
        }
        Ok(base)
    }

    /// Every descent into an expression passes through here, so this is the one
    /// place the depth has to be counted: parentheses re-enter via
    /// `parse_primary`, and unary `-`, `+` and `NOT` re-enter directly.
    pub(super) fn parse_prec(&mut self, min_prec: u8) -> PResult<Expr> {
        self.depth += 1;
        let r = self.parse_prec_inner(min_prec);
        self.depth -= 1;
        r
    }

    pub(super) fn parse_prec_inner(&mut self, min_prec: u8) -> PResult<Expr> {
        if self.depth > MAX_DEPTH {
            return err(format!("nesting is too deep (limit {} levels)", MAX_DEPTH));
        }

        // `NOT` is a prefix operator sitting between the comparisons and `AND`,
        // so its operand is everything that binds at least as tightly as a
        // comparison -- and no more.
        //
        // It used to take its operand at the *caller's* `min_prec`, which at
        // statement level is the lowest of all, so `NOT` swallowed whatever
        // followed it: `NOT A AND B` parsed as `NOT (A AND B)`. Taking the
        // operand at CMP_PREC keeps `NOT A = B` grouping as `NOT (A = B)` --
        // the form that actually matters -- while leaving `AND` to the loop
        // below, which is where it belongs.
        let mut left = if matches!(self.peek(), Token::Not) {
            self.advance();
            let operand = self.parse_prec(CMP_PREC)?;
            Expr::Unary {
                op: UnaryOp::Not,
                operand: Box::new(operand),
            }
        } else {
            self.parse_unary()?
        };

        // Parse binary operators with precedence climbing
        while let Some((prec, op)) = binary_op_info(self.peek()) {
            if prec < min_prec {
                break;
            }
            self.advance();
            // Every operator associates left to right, `^` included: GW-BASIC
            // and QuickBASIC evaluate `2 ^ 3 ^ 2` as `(2^3)^2` = 64. This used
            // to special-case `Pow` to bind right, giving 512.
            let next_min = prec + 1;
            let right = self.parse_prec(next_min)?;
            left = Expr::Binary {
                op,
                left: Box::new(left),
                right: Box::new(right),
            };
        }
        Ok(left)
    }

    pub(super) fn parse_unary(&mut self) -> PResult<Expr> {
        match self.peek() {
            Token::Minus => {
                self.advance();
                // `^` binds tighter than unary minus, so -2^2 is -(2^2) = -4,
                // per LANGREF's precedence table and GW-BASIC. Parsing the
                // operand at the power level is what folds the exponentiation
                // in before the negation.
                let operand = self.parse_prec(POWER_PREC)?;
                Ok(Expr::Unary {
                    op: UnaryOp::Neg,
                    operand: Box::new(operand),
                })
            }
            Token::Plus => {
                self.advance();
                self.parse_prec(POWER_PREC)
            }
            _ => self.parse_primary(),
        }
    }

    pub(super) fn parse_primary(&mut self) -> PResult<Expr> {
        match self.peek().clone() {
            Token::Integer(n) => {
                self.advance();
                Ok(Expr::Literal(Literal::Integer(n)))
            }
            Token::Float(f) => {
                self.advance();
                Ok(Expr::Literal(Literal::Float(f)))
            }
            Token::Long(n) => {
                self.advance();
                Ok(Expr::Literal(Literal::Long(n)))
            }
            Token::Single(f) => {
                self.advance();
                Ok(Expr::Literal(Literal::Single(f)))
            }
            Token::String(s) => {
                self.advance();
                Ok(Expr::Literal(Literal::String(s)))
            }
            Token::Ident(name) => {
                self.advance();
                if matches!(self.peek(), Token::LParen) {
                    self.advance();
                    let args = self.parse_expr_list()?;
                    self.expect(Token::RParen)?;

                    // `A(1)` is an array element or a call; the parser cannot
                    // tell, and used to guess from the DIM statements it had
                    // read so far. That made the AST depend on where the DIM
                    // was written -- the same source became FnCall before it
                    // and ArrayAccess after -- and ignored scope entirely, so a
                    // DIM inside a SUB changed how module-level code parsed.
                    // Sema resolves it against the finished symbol table.
                    self.parse_field_chain(Expr::FnCall { name, args })
                } else {
                    self.parse_field_chain(Expr::Variable(name))
                }
            }
            Token::LParen => {
                self.advance();
                let expr = self.parse_expression()?;
                self.expect(Token::RParen)?;
                Ok(match expr {
                    Expr::Variable(_)
                    | Expr::ArrayAccess { .. }
                    | Expr::FnCall { .. }
                    | Expr::Field { .. } => Expr::Paren(Box::new(expr)),
                    e => e,
                })
            }
            tok => err(format!(
                "unexpected {} in an expression",
                describe_token(&tok)
            )),
        }
    }

    pub(super) fn parse_expr_list(&mut self) -> PResult<Vec<Expr>> {
        let mut exprs = Vec::new();
        if matches!(self.peek(), Token::RParen) {
            return Ok(exprs);
        }
        exprs.push(self.parse_expression()?);
        while matches!(self.peek(), Token::Comma) {
            self.advance();
            exprs.push(self.parse_expression()?);
        }
        Ok(exprs)
    }
}
