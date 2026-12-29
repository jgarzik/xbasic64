//! Control flow, assignment, DATA, and miscellaneous statement parsing

// Copyright (c) 2025-2026 Jeff Garzik
// SPDX-License-Identifier: MIT

use super::*;

impl Parser {
    /// `SWAP a, b`
    pub(super) fn parse_swap(&mut self) -> PResult<StmtKind> {
        self.advance(); // consume SWAP
        let a = self.parse_lvalue()?;
        self.expect(Token::Comma)?;
        let b = self.parse_lvalue()?;
        Ok(StmtKind::Swap(a, b))
    }

    /// `CONST NAME = expr`
    pub(super) fn parse_const(&mut self) -> PResult<StmtKind> {
        self.advance(); // consume CONST
        let name = if let Token::Ident(n) = self.advance() {
            n
        } else {
            return err("Expected a name after CONST");
        };
        self.expect(Token::Eq)?;
        let value = self.parse_expression()?;
        let whole = match &value {
            Expr::Literal(Literal::Integer(n) | Literal::Long(n)) => Some(*n),
            _ => None,
        };
        self.consts.insert(name.to_uppercase(), whole);
        Ok(StmtKind::Const { name, value })
    }

    /// `EXIT FOR` / `EXIT DO` / `EXIT WHILE` / `EXIT SUB` / `EXIT FUNCTION`
    pub(super) fn parse_exit(&mut self) -> PResult<StmtKind> {
        self.advance(); // consume EXIT
        match self.advance() {
            Token::For => Ok(StmtKind::ExitLoop(LoopKind::For)),
            Token::Do => Ok(StmtKind::ExitLoop(LoopKind::Do)),
            Token::While => Ok(StmtKind::ExitLoop(LoopKind::While)),
            Token::Sub | Token::Function => Ok(StmtKind::ExitProc),
            tok => err(format!(
                "Expected FOR, DO, WHILE, SUB or FUNCTION after EXIT, got {}",
                describe_token(&tok)
            )),
        }
    }

    pub(super) fn parse_option_base(&mut self) -> PResult<StmtKind> {
        self.advance(); // consume OPTION
        self.expect(Token::Base)?;
        match self.advance() {
            Token::Integer(n @ (0 | 1)) => Ok(StmtKind::OptionBase(n)),
            tok => err(format!(
                "OPTION BASE takes 0 or 1, got {}",
                describe_token(&tok)
            )),
        }
    }

    pub(super) fn parse_lvalue(&mut self) -> PResult<LValue> {
        let name = if let Token::Ident(n) = self.advance() {
            n
        } else {
            return err("Expected variable name");
        };
        let indices = if matches!(self.peek(), Token::LParen) {
            self.advance();
            let args = self.parse_expr_list()?;
            self.expect(Token::RParen)?;
            Some(args)
        } else {
            None
        };
        // A record field path may follow: v.field.sub
        let fields = self.parse_field_path()?;
        Ok(LValue {
            name,
            indices,
            fields,
        })
    }

    pub(super) fn parse_let(&mut self) -> PResult<StmtKind> {
        self.advance(); // consume LET

        // LET introduces exactly the assignments that may also be written
        // without it, so it shares their parser rather than reimplementing a
        // subset -- which is why `LET Q.X = 3` and `LET MID$(S$,1,2) = "HE"`
        // used to be rejected.
        let stmt = self.parse_assignment_or_call()?;
        if let StmtKind::Call { name, .. } = &stmt {
            return err(format!("LET needs an assignment, but '{}' is a call", name));
        }
        Ok(stmt)
    }

    pub(super) fn parse_assignment_or_call(&mut self) -> PResult<StmtKind> {
        let name = if let Token::Ident(n) = self.advance() {
            n
        } else {
            return err("Expected identifier");
        };

        // A record field assignment: v.field... = value
        if matches!(self.peek(), Token::Dot) {
            let fields = self.parse_field_path()?;
            self.expect(Token::Eq)?;
            let value = self.parse_expression()?;
            return Ok(StmtKind::FieldAssign {
                target: LValue {
                    name,
                    indices: None,
                    fields,
                },
                value,
            });
        }

        // Check for array subscript or function call. A call without CALL
        // takes its arguments without parentheses, so `D (A)` -- however it
        // is spaced -- passes the expression `(A)`, a copy, as QuickBASIC
        // does; only a list, `D(A, B)`, is taken as the argument list.
        if matches!(self.peek(), Token::LParen) && !self.at_parenthesized_argument() {
            self.advance();

            // Could be array assignment or subroutine call
            // Look ahead to see if there's an = after )
            let args = self.parse_expr_list()?;
            self.expect(Token::RParen)?;

            // arr(i).field... = value
            if matches!(self.peek(), Token::Dot) {
                let fields = self.parse_field_path()?;
                self.expect(Token::Eq)?;
                let value = self.parse_expression()?;
                return Ok(StmtKind::FieldAssign {
                    target: LValue {
                        name,
                        indices: Some(args),
                        fields,
                    },
                    value,
                });
            }

            if matches!(self.peek(), Token::Eq) {
                self.advance();
                let value = self.parse_expression()?;

                // MID$(s, start [, len]) = value overwrites characters of an
                // existing string rather than assigning an array element.
                if name.to_uppercase() == "MID$" {
                    return self.mid_assign(args, value);
                }

                Ok(StmtKind::Let {
                    name,
                    indices: Some(args),
                    value,
                })
            } else {
                // Subroutine call
                Ok(StmtKind::Call { name, args })
            }
        } else if matches!(self.peek(), Token::Eq) {
            // Simple assignment
            self.advance();
            let value = self.parse_expression()?;
            Ok(StmtKind::Let {
                name,
                indices: None,
                value,
            })
        } else {
            // Subroutine call without parens
            let mut args = Vec::new();
            while !matches!(
                self.peek(),
                Token::Newline | Token::Rem | Token::Colon | Token::Eof | Token::Else
            ) {
                args.push(self.parse_expression()?);
                if matches!(self.peek(), Token::Comma) {
                    self.advance();
                } else {
                    break;
                }
            }
            Ok(StmtKind::Call { name, args })
        }
    }

    /// Build a `MID$(...) = value` statement from its parsed argument list.
    pub(super) fn mid_assign(&mut self, mut args: Vec<Expr>, value: Expr) -> PResult<StmtKind> {
        if args.len() < 2 || args.len() > 3 {
            return err("MID$ assignment takes a string, a start, and an optional length");
        }
        let len = if args.len() == 3 { args.pop() } else { None };
        let start = args.pop().expect("checked above");
        let target = expr_to_lvalue(args.pop().expect("checked above")).ok_or_else(|| {
            ParseError::Error("MID$ assignment requires a string variable".into())
        })?;
        Ok(StmtKind::MidAssign {
            target,
            start,
            len,
            value,
        })
    }

    pub(super) fn parse_if(&mut self) -> PResult<StmtKind> {
        let if_line = self.cur_line();
        self.advance(); // consume IF
        let condition = self.parse_expression()?;
        // GW-BASIC's `IF c GOTO n` / `IF c GO TO n` needs no THEN.
        let is_goto = matches!(self.peek(), Token::Goto)
            || (matches!(self.peek(), Token::Ident(n) if n.eq_ignore_ascii_case("GO"))
                && matches!(self.peek_at(1), Token::To));
        if is_goto {
            let then_branch = self.parse_single_line_branch()?;
            let else_branch = if matches!(self.peek(), Token::Else) {
                self.advance();
                Some(self.parse_single_line_branch()?)
            } else {
                None
            };
            return Ok(StmtKind::If {
                condition,
                then_branch,
                else_branch,
            });
        }
        self.expect(Token::Then)?;

        // A run of colons after THEN separates no statements, so the line ends
        // there and this is a block IF. Treating them as the start of a
        // statement -- as any non-newline token used to be -- made
        // `IF X = 1 THEN :` a one-line IF whose END IF was then unmatched.
        let mut ahead = 0;
        while matches!(self.peek_at(ahead), Token::Colon) {
            ahead += 1;
        }
        // `IF c THEN REM ...` is a classic single-line IF whose THEN body is
        // just the REM comment (unlike `IF c THEN ' ...`, which opens a block).
        if matches!(self.peek_at(ahead), Token::Rem) {
            for _ in 0..=ahead {
                self.advance();
            }
            return Ok(StmtKind::If {
                condition,
                then_branch: Vec::new(),
                else_branch: None,
            });
        }
        if matches!(self.peek_at(ahead), Token::Newline | Token::Eof) {
            for _ in 0..ahead {
                self.advance();
            }
        }

        // Check for single-line IF
        if !matches!(self.peek(), Token::Newline | Token::Eof) {
            // Single-line IF
            let then_branch = self.parse_single_line_branch()?;

            let else_branch = if matches!(self.peek(), Token::Else) {
                self.advance();
                Some(self.parse_single_line_branch()?)
            } else {
                None
            };

            return Ok(StmtKind::If {
                condition,
                then_branch,
                else_branch,
            });
        }

        // Block IF - parse body, handling ELSEIF as nested IF
        self.skip_newlines();
        let (then_branch, else_branch) = self.parse_if_body(if_line)?;

        Ok(StmtKind::If {
            condition,
            then_branch,
            else_branch,
        })
    }

    /// Parse one branch of a single-line IF: a colon-separated statement list.
    ///
    /// Everything after `THEN` up to `ELSE` or the end of the line is the THEN
    /// clause, and everything after `ELSE` is the ELSE clause. Taking only the
    /// first statement -- as this used to -- let the rest of the line escape
    /// the conditional and run unconditionally, so `IF X = 1 THEN PRINT "A" :
    /// PRINT "B"` printed `B` when X was 0. It also broke the ELSE form
    /// outright: the second statement became a sibling of the IF, leaving the
    /// `ELSE` to reach the top level as "ELSE without matching IF".
    ///
    /// The check for a terminator after the separator is what keeps a trailing
    /// colon from pulling in the next line: `parse_statement` skips a leading
    /// newline, so without it `IF C THEN PRINT "x" :` would swallow the
    /// statement below it.
    pub(super) fn parse_single_line_branch(&mut self) -> PResult<Vec<Stmt>> {
        let mut body = vec![self.parse_branch_statement()?];
        while matches!(self.peek(), Token::Colon) {
            self.advance();
            if matches!(
                self.peek(),
                Token::Else | Token::Newline | Token::Rem | Token::Eof
            ) {
                break;
            }
            body.push(self.parse_branch_statement()?);
        }
        Ok(body)
    }

    /// One statement of a single-line IF branch, where a bare line number is
    /// an implied GOTO.
    ///
    /// `IF X < 0 THEN 900` is how GW-BASIC spells its commonest branch, and it
    /// is unambiguous: no other statement may begin with a number, so this used
    /// to be rejected as "Unexpected token: Integer(900)".
    pub(super) fn parse_branch_statement(&mut self) -> PResult<Stmt> {
        let line = self.cur_line();
        if let Token::Integer(_) | Token::LineNumber(_) = self.peek() {
            let target = self.parse_goto_target()?;
            return Ok(Stmt {
                line,
                kind: StmtKind::Goto(target),
            });
        }
        self.parse_inner_statement()
    }

    /// Parse the body of an IF block, returning (then_branch, else_branch).
    /// Handles ELSEIF iteratively so long ELSEIF chains cannot overflow the
    /// parser's call stack, folding them right-to-left into nested IF nodes.
    pub(super) fn parse_if_body(
        &mut self,
        if_line: u32,
    ) -> PResult<(Vec<Stmt>, Option<Vec<Stmt>>)> {
        let (first_body, mut end) = self.parse_block_body("IF", "END IF", if_line)?;
        let mut chain: Vec<(u32, Expr, Vec<Stmt>)> = Vec::new();
        let final_else = loop {
            let elseif_line = self.cur_line();
            match end {
                BlockEnd::EndIf => break None,
                BlockEnd::Else => {
                    self.skip_newlines();
                    let else_body = self.parse_block(BlockEnd::EndIf, "IF", if_line)?;
                    break Some(else_body);
                }
                BlockEnd::ElseIf(condition) => {
                    self.skip_newlines();
                    let (body, next_end) = self.parse_block_body("IF", "END IF", if_line)?;
                    chain.push((elseif_line, condition, body));
                    end = next_end;
                }
                other => {
                    return Err(ParseError::ErrorAt(
                        if_line,
                        format!(
                            "IF needs END IF to close it, but {} came first",
                            other.keyword()
                        ),
                    ));
                }
            }
        };

        let mut else_branch = final_else;
        for (line, condition, then_branch) in chain.into_iter().rev() {
            else_branch = Some(vec![Stmt {
                line,
                kind: StmtKind::If {
                    condition,
                    then_branch,
                    else_branch,
                },
            }]);
        }
        Ok((first_body, else_branch))
    }

    pub(super) fn parse_for(&mut self) -> PResult<StmtKind> {
        let for_line = self.cur_line();
        self.advance(); // consume FOR
        let var = if let Token::Ident(n) = self.advance() {
            n
        } else {
            return err("Expected variable name after FOR");
        };

        self.expect(Token::Eq)?;
        let start = self.parse_expression()?;
        self.expect(Token::To)?;
        let end = self.parse_expression()?;

        let step = if matches!(self.peek(), Token::Step) {
            self.advance();
            Some(self.parse_expression()?)
        } else {
            None
        };

        self.skip_newlines();

        // Inspect the terminator rather than letting `parse_block` check only
        // its variant, so the control variable can be matched against this
        // loop's. `parse_do_loop` and `parse_if_body` take the same route.
        let (body, terminator) = self.parse_block_body("FOR", "NEXT", for_line)?;
        let BlockEnd::Next(mut names) = terminator else {
            return Err(ParseError::ErrorAt(
                for_line,
                format!(
                    "FOR needs NEXT to close it, but {} came first",
                    terminator.keyword()
                ),
            ));
        };

        // A bare NEXT closes the innermost loop, whichever it is. A named one
        // must name *this* loop: `FOR I ... NEXT J` used to compile, and with
        // two loops open it silently produced a nesting nobody wrote.
        if !names.is_empty() {
            let closes = names.remove(0);
            if closes != var {
                return Err(ParseError::ErrorAt(
                    for_line,
                    format!("FOR {} is closed by NEXT {}", var, closes),
                ));
            }
            // The rest belong to the loops enclosing this one.
            for name in names.into_iter().rev() {
                self.pending_next.push_front(name);
            }
        }

        Ok(StmtKind::For {
            var,
            start,
            end,
            step,
            body,
        })
    }

    pub(super) fn parse_while(&mut self) -> PResult<StmtKind> {
        let while_line = self.cur_line();
        self.advance(); // consume WHILE
        let condition = self.parse_expression()?;
        self.skip_newlines();

        let body = self.parse_block(BlockEnd::Wend, "WHILE", while_line)?;

        Ok(StmtKind::While { condition, body })
    }

    pub(super) fn parse_do_loop(&mut self) -> PResult<StmtKind> {
        let do_line = self.cur_line();
        self.advance(); // consume DO

        // Check for DO WHILE/UNTIL at start
        let (cond_at_start, is_until, condition) = match self.peek() {
            Token::While => {
                self.advance();
                (true, false, Some(self.parse_expression()?))
            }
            Token::Until => {
                self.advance();
                (true, true, Some(self.parse_expression()?))
            }
            _ => (false, false, None),
        };

        self.skip_newlines();

        let (body, end) = self.parse_block_body("DO", "LOOP", do_line)?;
        let (end_condition, end_is_until) = match end {
            BlockEnd::Loop => (None, false),
            BlockEnd::LoopWhile(cond) => (Some(cond), false),
            BlockEnd::LoopUntil(cond) => (Some(cond), true),
            other => {
                return Err(ParseError::ErrorAt(
                    do_line,
                    format!(
                        "DO needs LOOP to close it, but {} came first",
                        other.keyword()
                    ),
                ));
            }
        };

        // A loop tests at one end or the other. These used to be merged with
        // `condition.or(end_condition)`, which silently discarded the one on
        // the LOOP: `DO WHILE I < 3 ... LOOP UNTIL I > 100` ran on the WHILE
        // alone, with the UNTIL having no effect at all. Writing both is a
        // mistake about which test applies, so say so rather than pick one.
        if condition.is_some() && end_condition.is_some() {
            return err(
                "a DO loop may test its condition at only one end, not on both DO and LOOP",
            );
        }

        Ok(StmtKind::DoLoop {
            condition: condition.or(end_condition),
            cond_at_start,
            is_until: if cond_at_start {
                is_until
            } else {
                end_is_until
            },
            body,
        })
    }

    pub(super) fn parse_select_case(&mut self) -> PResult<StmtKind> {
        let select_line = self.cur_line();
        self.advance(); // consume SELECT
        self.expect(Token::Case)?;
        let expr = self.parse_expression()?;
        self.skip_newlines();

        let mut cases: Vec<(Option<Vec<CaseClause>>, Vec<Stmt>)> = Vec::new();

        // Parse CASE blocks until END SELECT
        loop {
            // The body loop below stops at end of file rather than spinning, so
            // this is where an unterminated SELECT CASE is caught. It used to
            // fall through to `expect(Token::Case)` and report "Expected Case,
            // got Eof" against the last line of the file.
            if matches!(self.peek(), Token::Eof) {
                return Err(ParseError::ErrorAt(
                    select_line,
                    "SELECT CASE is missing its END SELECT".to_string(),
                ));
            }

            // Check for END SELECT
            if self.at_end_select() {
                // Consume END SELECT
                if matches!(self.peek(), Token::End) {
                    self.advance();
                    self.expect(Token::Select)?;
                } else {
                    self.advance(); // consume ENDSELECT
                }
                break;
            }

            // Expect CASE keyword
            self.expect(Token::Case)?;

            // Check for CASE ELSE
            let case_value = if matches!(self.peek(), Token::Else) {
                self.advance();
                None
            } else {
                Some(self.parse_case_clauses()?)
            };

            self.skip_newlines();

            // Parse case body until next CASE or END SELECT
            let mut body = Vec::new();
            loop {
                // Check for terminators before parsing statement. A bare END is
                // a statement, not a terminator: only END SELECT ends the body.
                if self.at_end_select() || matches!(self.peek(), Token::Case | Token::Eof) {
                    break;
                }

                body.push(self.parse_inner_statement()?);
                self.skip_newlines();
            }

            cases.push((case_value, body));
        }

        Ok(StmtKind::SelectCase { expr, cases })
    }

    /// Parse the alternatives of one `CASE`, which may be values, ranges or
    /// `IS` comparisons, separated by commas.
    pub(super) fn parse_case_clauses(&mut self) -> PResult<Vec<CaseClause>> {
        let mut clauses = Vec::new();
        loop {
            // `CASE IS > 100` compares the selector against a value.
            let is_comparison = matches!(self.peek(), Token::Ident(n) if n == "IS");
            if is_comparison {
                self.advance();
                let op = match self.advance() {
                    Token::Eq => BinaryOp::Eq,
                    Token::Ne => BinaryOp::Ne,
                    Token::Lt => BinaryOp::Lt,
                    Token::Gt => BinaryOp::Gt,
                    Token::Le => BinaryOp::Le,
                    Token::Ge => BinaryOp::Ge,
                    tok => {
                        return err(format!(
                            "Expected a comparison after CASE IS, got {}",
                            describe_token(&tok)
                        ));
                    }
                };
                clauses.push(CaseClause::Compare(op, self.parse_expression()?));
            } else {
                let first = self.parse_expression()?;
                // `CASE 1 TO 10` is an inclusive range.
                if matches!(self.peek(), Token::To) {
                    self.advance();
                    let last = self.parse_expression()?;
                    clauses.push(CaseClause::Range(first, last));
                } else {
                    clauses.push(CaseClause::Value(first));
                }
            }

            if matches!(self.peek(), Token::Comma) {
                self.advance();
            } else {
                break;
            }
        }
        Ok(clauses)
    }

    pub(super) fn parse_goto(&mut self) -> PResult<StmtKind> {
        self.advance(); // consume GOTO
        let target = self.parse_goto_target()?;
        Ok(StmtKind::Goto(target))
    }

    pub(super) fn parse_gosub(&mut self) -> PResult<StmtKind> {
        self.advance(); // consume GOSUB
        let target = self.parse_goto_target()?;
        Ok(StmtKind::Gosub(target))
    }

    pub(super) fn parse_goto_target(&mut self) -> PResult<GotoTarget> {
        match self.advance() {
            Token::Integer(n) => Ok(GotoTarget::Line(n as u32)),
            Token::LineNumber(n) => Ok(GotoTarget::Line(n)),
            Token::Ident(name) => Ok(GotoTarget::Label(name)),
            tok => err(format!(
                "expected a line number or label, got {}",
                describe_token(&tok)
            )),
        }
    }

    /// `ON expr GOTO t, ...` and `ON expr GOSUB t, ...`, which differ only in
    /// the one keyword and in whether the subroutine comes back.
    pub(super) fn parse_on_goto(&mut self) -> PResult<StmtKind> {
        self.advance(); // consume ON

        // `ON ERROR GOTO n` is a different statement that happens to share a
        // first word. Recognised positionally, like ERASE and LSET, so ERROR
        // stays available to the UNSUPPORTED table everywhere else.
        if matches!(self.peek(), Token::Ident(n) if n.eq_ignore_ascii_case("ERROR")) {
            self.advance(); // consume ERROR
            let is_goto = match self.advance() {
                Token::Goto => true,
                Token::Ident(n) if n.eq_ignore_ascii_case("GO") => {
                    matches!(self.advance(), Token::To)
                }
                _ => false,
            };
            if !is_goto {
                return err("ON ERROR must be followed by GOTO");
            }
            // GW-BASIC spells "stop trapping" as GOTO 0, and there is no line
            // 0 to check against, so it is folded away here.
            if matches!(self.peek(), Token::Integer(0)) {
                self.advance();
                return Ok(StmtKind::OnError(None));
            }
            return Ok(StmtKind::OnError(Some(self.parse_goto_target()?)));
        }

        // `ON TIMER(n) GOSUB` and its kin arm event trapping. They parse as a
        // computed GOSUB on the value of TIMER(n), which compiled and then
        // branched on the time of day.
        if let Token::Ident(n) = self.peek() {
            let upper = n.to_uppercase();
            if matches!(
                upper.as_str(),
                "TIMER" | "KEY" | "COM" | "PEN" | "PLAY" | "STRIG"
            ) && matches!(self.peek_at(1), Token::LParen)
            {
                return err(format!(
                    "ON {}(...) is event trapping, which is not supported",
                    upper
                ));
            }
        }

        let expr = self.parse_expression()?;
        let is_gosub = match self.advance() {
            Token::Goto => false,
            Token::Gosub => true,
            Token::Ident(n) if n.eq_ignore_ascii_case("GO") => match self.advance() {
                Token::To => false,
                Token::Sub => true,
                tok => {
                    return err(format!(
                        "Expected TO or SUB after GO, got {}",
                        describe_token(&tok)
                    ));
                }
            },
            tok => {
                return err(format!(
                    "Expected GOTO or GOSUB after ON, got {}",
                    describe_token(&tok)
                ));
            }
        };

        let mut targets = Vec::new();
        loop {
            targets.push(self.parse_goto_target()?);
            if matches!(self.peek(), Token::Comma) {
                self.advance();
            } else {
                break;
            }
        }

        Ok(if is_gosub {
            StmtKind::OnGosub { expr, targets }
        } else {
            StmtKind::OnGoto { expr, targets }
        })
    }

    /// `DATA item, item, ...`, where the items arrived as raw source text.
    ///
    /// The lexer hands over the whole operand verbatim (see
    /// `Lexer::read_data_text`), because a DATA item is not an expression: it is
    /// a literal run of characters, and tokenizing it would uppercase words and
    /// renormalize numbers. This used to accept only Integer, Float, String and
    /// a leading minus, so `DATA hello, world` ended the list at `hello` -- and
    /// silently, since the loop simply broke, leaving the word to be parsed as a
    /// fresh statement and produce an error about the word rather than the DATA.
    pub(super) fn parse_data(&mut self, text: &str) -> PResult<StmtKind> {
        self.advance(); // consume the DATA token
        Ok(StmtKind::Data(split_data_items(text)))
    }

    pub(super) fn parse_read(&mut self) -> PResult<StmtKind> {
        self.advance(); // consume READ
        let mut vars = Vec::new();

        while matches!(self.peek(), Token::Ident(_)) {
            vars.push(self.parse_lvalue()?);
            if matches!(self.peek(), Token::Comma) {
                self.advance();
            } else {
                break;
            }
        }

        Ok(StmtKind::Read(vars))
    }

    /// `ERASE A, B` -- one or more array names.
    ///
    /// Contextual rather than reserved, like CALL above it: LANGREF's own
    /// `ON ... GOSUB Draw, Erase` example uses the word as a label, and a
    /// reserved ERASE would take that name away from every program.
    /// `RESUME`, `RESUME NEXT`, `RESUME 0`, `RESUME <line|label>`.
    pub(super) fn parse_resume(&mut self) -> PResult<StmtKind> {
        self.advance(); // consume RESUME
        // GW-BASIC spells "retry the failing statement" as either a bare
        // RESUME or RESUME 0, so the two are folded together here.
        if matches!(
            self.peek(),
            Token::Newline | Token::Rem | Token::Colon | Token::Else | Token::Eof
        ) {
            return Ok(StmtKind::Resume(ResumeTarget::Same));
        }
        if matches!(self.peek(), Token::Integer(0)) {
            self.advance();
            return Ok(StmtKind::Resume(ResumeTarget::Same));
        }
        if matches!(self.peek(), Token::Next) {
            self.advance();
            return Ok(StmtKind::Resume(ResumeTarget::Next));
        }
        Ok(StmtKind::Resume(ResumeTarget::At(
            self.parse_goto_target()?,
        )))
    }

    /// `ERROR n` -- raise an error by GW-BASIC's number for it.
    pub(super) fn parse_raise_error(&mut self) -> PResult<StmtKind> {
        self.advance(); // consume ERROR
        Ok(StmtKind::RaiseError(self.parse_expression()?))
    }

    pub(super) fn parse_erase(&mut self) -> PResult<StmtKind> {
        self.advance(); // consume ERASE
        let mut names = Vec::new();
        loop {
            let Token::Ident(name) = self.advance() else {
                return err("ERASE needs an array name");
            };
            names.push(name);
            if matches!(self.peek(), Token::Comma) {
                self.advance();
            } else {
                break;
            }
        }
        Ok(StmtKind::Erase(names))
    }

    /// `DEFINT A-Z`, `DEFSTR S`, `DEFINT A, C-E`.
    ///
    /// Each clause is a single letter or an inclusive range of them. The lexer
    /// has already upper-cased the identifiers, so `a-z` and `A-Z` arrive the
    /// same.
    pub(super) fn parse_def_type(&mut self, word: DataTypeWord) -> PResult<StmtKind> {
        self.advance(); // consume DEFINT/DEFLNG/...
        let ty = match word {
            DataTypeWord::Integer => DataType::Integer,
            DataTypeWord::Long => DataType::Long,
            DataTypeWord::Single => DataType::Single,
            DataTypeWord::Double => DataType::Double,
            DataTypeWord::String => DataType::String,
        };

        let mut ranges = Vec::new();
        loop {
            let first = self.def_type_letter()?;
            let last = if matches!(self.peek(), Token::Minus) {
                self.advance();
                self.def_type_letter()?
            } else {
                first
            };
            if last < first {
                return err(format!(
                    "the letter range {}-{} runs backwards",
                    first, last
                ));
            }
            ranges.push((first, last));
            if matches!(self.peek(), Token::Comma) {
                self.advance();
            } else {
                break;
            }
        }
        Ok(StmtKind::DefType { ty, ranges })
    }

    /// One letter of a `DEF*` range.
    ///
    /// A single letter lexes as an identifier, so this checks the length here
    /// rather than trusting the token.
    pub(super) fn def_type_letter(&mut self) -> PResult<char> {
        let tok = self.advance();
        if let Token::Ident(name) = &tok {
            let mut chars = name.chars();
            if let (Some(c), None) = (chars.next(), chars.next())
                && c.is_ascii_alphabetic()
            {
                return Ok(c);
            }
        }
        err(format!(
            "expected a single letter in the range, got {}",
            describe_token(&tok)
        ))
    }

    /// `RANDOMIZE`, `RANDOMIZE n`, `RANDOMIZE TIMER`.
    ///
    /// `TIMER` needs no special case: it is an ordinary builtin, so the general
    /// expression form covers it.
    pub(super) fn parse_randomize(&mut self) -> PResult<StmtKind> {
        self.advance(); // consume RANDOMIZE
        let seed = if matches!(
            self.peek(),
            Token::Newline | Token::Rem | Token::Colon | Token::Else | Token::Eof
        ) {
            None
        } else {
            Some(self.parse_expression()?)
        };
        Ok(StmtKind::Randomize(seed))
    }

    pub(super) fn parse_restore(&mut self) -> PResult<StmtKind> {
        self.advance(); // consume RESTORE
        let target = if matches!(self.peek(), Token::Integer(_) | Token::Ident(_)) {
            Some(self.parse_goto_target()?)
        } else {
            None
        };
        Ok(StmtKind::Restore(target))
    }

    /// `CLEAR [, [mem][, stack]]`
    pub(super) fn parse_clear(&mut self) -> PResult<StmtKind> {
        self.advance(); // consume CLEAR
        let ends = |t: &Token| {
            matches!(
                t,
                Token::Newline | Token::Rem | Token::Colon | Token::Else | Token::Eof
            )
        };
        let mut args = Vec::new();
        if !ends(self.peek()) {
            // Up to 3 optional comma-separated numeric compatibility arguments.
            for slot in 0..3 {
                if !matches!(self.peek(), Token::Comma) && !ends(self.peek()) {
                    args.push(self.parse_expression()?);
                }
                if matches!(self.peek(), Token::Comma) {
                    if slot == 2 {
                        return err("CLEAR takes at most three arguments");
                    }
                    self.advance();
                } else {
                    break;
                }
            }
        }
        Ok(StmtKind::Clear(args))
    }

    /// `CALL Name(args)` or `CALL Name` -- the explicit form of a procedure
    /// call, which GW-BASIC and QuickBASIC both accept.
    ///
    /// Recognised only in statement position before a name, like the
    /// random-access statement names, so a program may still use CALL for a
    /// variable of its own. Without this the word parsed as a paren-less call
    /// to a subroutine named CALL, and the diagnostic complained about the
    /// callee rather than about CALL.
    pub(super) fn parse_call(&mut self) -> PResult<StmtKind> {
        self.advance(); // consume CALL
        let Token::Ident(name) = self.advance() else {
            return err("Expected a procedure name after CALL");
        };
        let args = if matches!(self.peek(), Token::LParen) {
            self.advance();
            let args = self.parse_expr_list()?;
            self.expect(Token::RParen)?;
            args
        } else {
            Vec::new()
        };
        Ok(StmtKind::Call { name, args })
    }
}
