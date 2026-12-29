//! Declarations, TYPE records, and SUB/FUNCTION procedure parsing

// Copyright (c) 2025-2026 Jeff Garzik
// SPDX-License-Identifier: MIT

use super::*;

impl Parser {
    /// `DEF FNname(params) = expr`
    ///
    /// Desugared straight into an ordinary FUNCTION whose body assigns the
    /// expression to the function name. That reuses the whole procedure path
    /// and, unlike macro substitution, evaluates each argument exactly once.
    pub(super) fn parse_def_fn(&mut self) -> PResult<StmtKind> {
        self.advance(); // consume DEF
        let name = if let Token::Ident(n) = self.advance() {
            n
        } else {
            return err("Expected a function name after DEF");
        };
        if name.eq_ignore_ascii_case("SEG") {
            return err(
                "DEF SEG is not supported: it selects an 8086 segment, and a flat 64-bit address space has no segments",
            );
        }
        if !name.to_uppercase().starts_with("FN") {
            return err(format!("DEF function name '{}' must begin with FN", name));
        }

        // parse_param_list expects the parenthesis to be consumed already.
        let params = if matches!(self.peek(), Token::LParen) {
            self.advance();
            let p = self.parse_param_list()?;
            self.expect(Token::RParen)?;
            p
        } else {
            Vec::new()
        };

        self.expect(Token::Eq)?;
        let line = self.cur_line();
        let value = self.parse_expression()?;

        Ok(StmtKind::Function {
            name: name.clone(),
            params,
            ret_ty: None,
            is_static: false,
            def_fn: true,
            body: vec![Stmt {
                line,
                kind: StmtKind::Let {
                    name,
                    indices: None,
                    value,
                },
            }],
        })
    }

    pub(super) fn parse_dim(&mut self) -> PResult<StmtKind> {
        self.advance(); // consume DIM
        let shared = matches!(self.peek(), Token::Ident(n) if n.eq_ignore_ascii_case("SHARED"));
        if shared {
            self.advance();
        }
        Ok(StmtKind::Dim {
            decls: self.parse_dim_list()?,
            shared,
        })
    }

    /// `STATIC` after a procedure's header.
    pub(super) fn take_static(&mut self) -> bool {
        let is_static = matches!(self.peek(), Token::Ident(n) if n.eq_ignore_ascii_case("STATIC"));
        if is_static {
            self.advance();
        }
        is_static
    }

    /// The names of a SHARED or STATIC statement: `a`, `b()` for an array,
    /// `c AS T` with a type.
    pub(super) fn parse_scope_items(&mut self) -> PResult<Vec<ScopeItem>> {
        let mut items = Vec::new();
        loop {
            let Token::Ident(name) = self.advance() else {
                return err("Expected a variable or array name");
            };
            let mut array = false;
            if matches!(self.peek(), Token::LParen) {
                self.advance();
                self.expect(Token::RParen)?;
                array = true;
            }
            let ty = if matches!(self.peek(), Token::As) {
                self.advance();
                Some(self.parse_type_ref()?)
            } else {
                None
            };
            items.push(ScopeItem { name, array, ty });
            if matches!(self.peek(), Token::Comma) {
                self.advance();
            } else {
                break;
            }
        }
        Ok(items)
    }

    /// Parse the `name(bounds), name(bounds), ...` part shared by DIM and REDIM.
    /// Parse the declarator list shared by DIM and REDIM.
    ///
    /// Each declarator is `name`, `name(bounds)`, or either of those followed
    /// by `AS type`, and they may be mixed in one statement.
    pub(super) fn parse_dim_list(&mut self) -> PResult<Vec<Declarator>> {
        let mut decls = Vec::new();

        loop {
            let name = if let Token::Ident(n) = self.advance() {
                n
            } else {
                return err("Expected a variable or array name");
            };

            // Each bound is `upper`, or `lower TO upper` as in QuickBASIC.
            let mut lowers = Vec::new();
            let dimensions = if matches!(self.peek(), Token::LParen) {
                self.advance();
                let mut dims = Vec::new();
                // `DIM A()` declares no dimensions; sema says so.
                while !matches!(self.peek(), Token::RParen) {
                    let first = self.parse_expression()?;
                    if matches!(self.peek(), Token::To) {
                        self.advance();
                        lowers.push(Some(first));
                        dims.push(self.parse_expression()?);
                    } else {
                        lowers.push(None);
                        dims.push(first);
                    }
                    if matches!(self.peek(), Token::Comma) {
                        self.advance();
                    } else {
                        break;
                    }
                }
                self.expect(Token::RParen)?;
                Some(dims)
            } else {
                None
            };

            let ty = if matches!(self.peek(), Token::As) {
                self.advance();
                Some(self.parse_type_ref()?)
            } else {
                None
            };

            decls.push(Declarator {
                name,
                dimensions,
                lowers,
                ty,
            });

            if matches!(self.peek(), Token::Comma) {
                self.advance();
            } else {
                break;
            }
        }

        Ok(decls)
    }

    /// `REDIM [PRESERVE] A(bounds), B(bounds), ...`
    pub(super) fn parse_redim(&mut self) -> PResult<StmtKind> {
        self.advance(); // consume REDIM
        let preserve = if matches!(self.peek(), Token::Preserve) {
            self.advance();
            true
        } else {
            false
        };
        let decls = self.parse_dim_list()?;
        Ok(StmtKind::Redim { decls, preserve })
    }

    /// Parse a type name in an `AS` clause.
    ///
    /// The built-in type names are matched here rather than made keywords: as
    /// keywords they would collide with ordinary uses of the same words, and
    /// both `FUNCTION Double(X)` and `STRING$(...)` are real programs.
    pub(super) fn parse_type_ref(&mut self) -> PResult<TypeRef> {
        let Token::Ident(name) = self.advance() else {
            return err("Expected a type name");
        };
        match name.to_uppercase().as_str() {
            "INTEGER" => Ok(TypeRef::Integer),
            "LONG" => Ok(TypeRef::Long),
            "SINGLE" => Ok(TypeRef::Single),
            "DOUBLE" => Ok(TypeRef::Double),
            "STRING" => {
                // STRING * n declares a fixed-length string, whose width may
                // be a CONST defined earlier (capped at QuickBASIC's 32767).
                if matches!(self.peek(), Token::Star) {
                    const MAX_FIXED_STRING: i64 = 32767;
                    self.advance();
                    let width = match self.advance() {
                        Token::Integer(n) | Token::Long(n) if n > 0 => n,
                        Token::Ident(c) => match self.consts.get(&c.to_uppercase()) {
                            Some(Some(n)) if *n > 0 => *n,
                            Some(_) => {
                                return err(format!(
                                    "STRING * {c} needs a positive whole number, but CONST '{c}' is not written as one"
                                ));
                            }
                            None => {
                                return err(format!(
                                    "STRING * {c} needs a length, and '{c}' is not a CONST defined before this line"
                                ));
                            }
                        },
                        tok => {
                            return err(format!(
                                "Expected a positive length after STRING *, got {}",
                                describe_token(&tok)
                            ));
                        }
                    };
                    if width > MAX_FIXED_STRING {
                        return err(format!(
                            "STRING * {} exceeds the maximum fixed-length string size of {}",
                            width, MAX_FIXED_STRING
                        ));
                    }
                    Ok(TypeRef::FixedString(width as usize))
                } else {
                    // A plain STRING is variable-length. A TYPE field cannot
                    // be, and `parse_type_def` says so.
                    Ok(TypeRef::FixedString(0))
                }
            }
            _ => Ok(TypeRef::Record(name)),
        }
    }

    /// `TYPE name` ... `END TYPE`
    pub(super) fn parse_type_def(&mut self) -> PResult<StmtKind> {
        self.advance(); // consume TYPE
        let name = if let Token::Ident(n) = self.advance() {
            n
        } else {
            return err("Expected a type name after TYPE");
        };
        self.skip_newlines();

        let mut fields = Vec::new();
        loop {
            // END TYPE, in either spelling, closes the definition.
            if matches!(self.peek(), Token::EndType) {
                self.advance();
                break;
            }
            if matches!(self.peek(), Token::End) && matches!(self.peek_at(1), Token::Type) {
                self.advance();
                self.advance();
                break;
            }
            if matches!(self.peek(), Token::Eof) {
                return err(format!("TYPE '{}' is missing its END TYPE", name));
            }

            let field = if let Token::Ident(f) = self.advance() {
                f
            } else {
                return err("Expected a field name");
            };
            self.expect(Token::As)?;
            // A bad field costs only its own line, so the END TYPE is still
            // found: returning the error left the rest of the TYPE to be read
            // as statements, and each field became a complaint of its own.
            let ty = match self.parse_type_ref() {
                Ok(TypeRef::FixedString(0)) => Err(ParseError::Error(
                    "A STRING field needs a fixed length, as in STRING * 20".to_string(),
                )),
                other => other,
            };
            match ty {
                Ok(ty) => fields.push(FieldDecl { name: field, ty }),
                Err(e) => {
                    self.record(e);
                    while !matches!(self.peek(), Token::Newline | Token::Eof) {
                        self.advance();
                    }
                }
            }
            self.skip_newlines();
        }

        Ok(StmtKind::TypeDef { name, fields })
    }

    pub(super) fn parse_sub(&mut self) -> PResult<StmtKind> {
        let sub_line = self.cur_line();
        self.advance(); // consume SUB
        let name = if let Token::Ident(n) = self.advance() {
            n
        } else {
            return err("Expected subroutine name");
        };

        let params = if matches!(self.peek(), Token::LParen) {
            self.advance();
            let params = self.parse_param_list()?;
            self.expect(Token::RParen)?;
            params
        } else {
            Vec::new()
        };

        // A SUB has no result, so an `AS` clause here has nothing to describe.
        if matches!(self.peek(), Token::As) {
            return err(format!(
                "a SUB has no return value, so '{}' cannot be declared AS a type; use a FUNCTION",
                name
            ));
        }
        let is_static = self.take_static();

        self.skip_newlines();

        let body = self.parse_block(BlockEnd::EndSub, &format!("SUB '{}'", name), sub_line)?;

        Ok(StmtKind::Sub {
            name,
            params,
            body,
            is_static,
        })
    }

    /// `FUNCTION name(params)` ... `END FUNCTION`
    pub(super) fn parse_function(&mut self) -> PResult<StmtKind> {
        let fn_line = self.cur_line();
        self.advance(); // consume FUNCTION
        let name = if let Token::Ident(n) = self.advance() {
            n
        } else {
            return err("Expected function name");
        };

        let params = if matches!(self.peek(), Token::LParen) {
            self.advance();
            let params = self.parse_param_list()?;
            self.expect(Token::RParen)?;
            params
        } else {
            Vec::new()
        };

        // `FUNCTION f AS T` gives the result a declared type. This used to be
        // recorded in a parser-local map that nothing ever read, so the result
        // silently fell back to the name's suffix -- Double, in most cases.
        let mut ret_ty = None;
        if matches!(self.peek(), Token::As) {
            self.advance();
            let ty = self.parse_type_ref()?;
            if let TypeRef::Record(r) = &ty {
                return err(format!(
                    "a FUNCTION cannot return the record type '{}'; use a SUB with a record parameter",
                    r
                ));
            }
            ret_ty = Some(ty);
        }
        let is_static = self.take_static();

        self.skip_newlines();

        let body = self.parse_block(
            BlockEnd::EndFunction,
            &format!("FUNCTION '{}'", name),
            fn_line,
        )?;

        Ok(StmtKind::Function {
            name,
            params,
            ret_ty,
            body,
            is_static,
            def_fn: false,
        })
    }

    /// `DECLARE SUB name (params)` or `DECLARE FUNCTION name (params) [AS T]`:
    /// a procedure's signature ahead of its definition, which sema checks the
    /// definition against. QuickBASIC writes these at the top of every module.
    pub(super) fn parse_declare(&mut self) -> PResult<StmtKind> {
        self.advance(); // consume DECLARE
        let is_function = matches!(self.advance(), Token::Function);
        let Token::Ident(name) = self.advance() else {
            return err("Expected a procedure name after DECLARE");
        };
        let params = if matches!(self.peek(), Token::LParen) {
            self.advance();
            let params = self.parse_param_list()?;
            self.expect(Token::RParen)?;
            params
        } else {
            Vec::new()
        };
        let ret_ty = if is_function && matches!(self.peek(), Token::As) {
            self.advance();
            Some(self.parse_type_ref()?)
        } else {
            None
        };
        Ok(StmtKind::Declare {
            name,
            is_function,
            params,
            ret_ty,
        })
    }

    pub(super) fn parse_param_list(&mut self) -> PResult<Vec<Param>> {
        let mut params = Vec::new();
        while let Token::Ident(name) = self.peek().clone() {
            self.advance();
            // `BYVAL name` passes a copy.
            let (byval, name) = if name.eq_ignore_ascii_case("BYVAL")
                && let Token::Ident(real) = self.peek().clone()
            {
                self.advance();
                (true, real)
            } else {
                (false, name)
            };
            // `name()` is an array.
            let array = if matches!(self.peek(), Token::LParen) {
                self.advance();
                self.expect(Token::RParen)?;
                true
            } else {
                false
            };
            if array && byval {
                return err(format!(
                    "array parameter '{}' cannot be BYVAL; an array is always passed by reference",
                    name
                ));
            }
            // `name AS Type` declares a typed parameter, including a record.
            let ty = if matches!(self.peek(), Token::As) {
                self.advance();
                Some(self.parse_type_ref()?)
            } else {
                None
            };
            params.push(Param {
                name,
                byval,
                array,
                ty,
            });
            if matches!(self.peek(), Token::Comma) {
                self.advance();
            } else {
                break;
            }
        }
        Ok(params)
    }
}
