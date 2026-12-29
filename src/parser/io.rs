//! Console and file I/O statement parsing

// Copyright (c) 2025-2026 Jeff Garzik
// SPDX-License-Identifier: MIT

use super::*;

impl Parser {
    pub(super) fn parse_print(&mut self, write: bool) -> PResult<StmtKind> {
        self.advance(); // consume PRINT or WRITE

        // Check for PRINT #n (file output)
        let file_num = if matches!(self.peek(), Token::Hash) {
            let num = self.parse_file_number()?;
            if matches!(self.peek(), Token::Comma) {
                self.advance(); // consume comma after file number
            }
            Some(num)
        } else {
            None
        };

        // PRINT USING "fmt"; items
        let using = if matches!(self.peek(), Token::Using) {
            self.advance();
            let fmt = self.parse_expression()?;
            // GW-BASIC separates the format from the values with ; or ,
            if matches!(self.peek(), Token::Semicolon | Token::Comma) {
                self.advance();
            }
            Some(fmt)
        } else {
            None
        };

        let mut items = Vec::new();
        let mut newline = true;

        while !matches!(
            self.peek(),
            Token::Newline | Token::Rem | Token::Colon | Token::Eof | Token::Else
        ) {
            if matches!(self.peek(), Token::Semicolon) {
                self.advance();
                items.push(PrintItem::Empty);
                newline = false;
            } else if matches!(self.peek(), Token::Comma) {
                self.advance();
                items.push(PrintItem::Tab);
                newline = false;
            } else {
                let expr = self.parse_expression()?;
                items.push(PrintItem::Expr(expr));
                newline = true;
            }
        }

        // WRITE always ends its line, so a trailing separator does not
        // suppress the newline the way it does for PRINT.
        let newline = newline || write;

        Ok(StmtKind::Print {
            file_num,
            items,
            newline,
            using,
            write,
        })
    }

    pub(super) fn parse_input(&mut self) -> PResult<StmtKind> {
        self.advance(); // consume INPUT
        self.skip_input_suppressor();

        // Check for INPUT #n (file input)
        if matches!(self.peek(), Token::Hash) {
            let file_num = self.parse_file_number()?;
            if matches!(self.peek(), Token::Comma) {
                self.advance(); // consume comma after file number
            }

            let mut vars = Vec::new();
            while matches!(self.peek(), Token::Ident(_)) {
                vars.push(self.parse_lvalue()?);
                if matches!(self.peek(), Token::Comma) {
                    self.advance();
                } else {
                    break;
                }
            }

            return Ok(StmtKind::Input {
                prompt: None,
                // A file read prompts for nothing.
                query: false,
                vars,
                file_num: Some(file_num),
            });
        }

        let mut prompt = None;
        let mut vars = Vec::new();
        // A promptless INPUT still asks: GW-BASIC prints a bare `? `.
        let mut query = true;

        // Check for prompt string
        if let Token::String(s) = self.peek().clone() {
            self.advance();
            prompt = Some(s);
            // The separator decides whether a question mark follows the
            // prompt: `;` adds one, `,` suppresses it. Both were accepted and
            // the choice thrown away, so neither form ever printed one.
            match self.peek() {
                Token::Semicolon => {
                    self.advance();
                }
                Token::Comma => {
                    self.advance();
                    query = false;
                }
                _ => {}
            }
        }

        // Read variable names
        while matches!(self.peek(), Token::Ident(_)) {
            vars.push(self.parse_lvalue()?);
            if matches!(self.peek(), Token::Comma) {
                self.advance();
            } else {
                break;
            }
        }

        Ok(StmtKind::Input {
            prompt,
            query,
            vars,
            file_num: None,
        })
    }

    /// Consume the optional `;` that may precede an INPUT prompt.
    ///
    /// In GW-BASIC this suppresses the newline echoed when the operator presses
    /// Return, so the next PRINT continues the same line. That newline is the
    /// terminal's echo here -- neither runtime prints one -- so there is nothing
    /// on our side to suppress and the form is accepted and ignored. Rejecting
    /// it outright would refuse a program for asking about a difference it
    /// cannot observe. LANGREF says so.
    pub(super) fn skip_input_suppressor(&mut self) {
        if matches!(self.peek(), Token::Semicolon) {
            self.advance();
        }
    }

    pub(super) fn parse_line_input(&mut self) -> PResult<StmtKind> {
        self.advance(); // consume LINE
        if !matches!(self.peek(), Token::Input) {
            return err("LINE draws graphics, which is not supported; LINE INPUT reads a line");
        }
        self.advance(); // consume INPUT
        self.skip_input_suppressor();

        // LINE INPUT #n, Var$ -- documented in LANGREF but never parsed.
        let file_num = if matches!(self.peek(), Token::Hash) {
            let num = self.parse_file_number()?;
            if matches!(self.peek(), Token::Comma) {
                self.advance();
            }
            Some(num)
        } else {
            None
        };

        let mut prompt = None;

        // Check for prompt string. Unlike INPUT, LINE INPUT never adds a
        // question mark, so the separator carries no meaning here.
        if let Token::String(s) = self.peek().clone() {
            self.advance();
            prompt = Some(s);
            if matches!(self.peek(), Token::Comma | Token::Semicolon) {
                self.advance();
            }
        }

        if !matches!(self.peek(), Token::Ident(_)) {
            return err("Expected variable name after LINE INPUT");
        }
        let var = self.parse_lvalue()?;

        Ok(StmtKind::LineInput {
            prompt,
            var,
            file_num,
        })
    }

    /// `CLS [0|1|2]`
    pub(super) fn parse_cls(&mut self) -> PResult<StmtKind> {
        self.advance(); // consume CLS
        let mode = if matches!(
            self.peek(),
            Token::Newline | Token::Rem | Token::Colon | Token::Else | Token::Eof
        ) {
            None
        } else {
            Some(self.parse_expression()?)
        };
        Ok(StmtKind::Cls(mode))
    }

    /// `LOCATE [row][, [col][, [cursor][, [start][, stop]]]]`.
    pub(super) fn parse_locate(&mut self) -> PResult<StmtKind> {
        self.advance(); // consume LOCATE
        let (row, col) = self.parse_two_optional_args()?;
        let ends = |t: &Token| {
            matches!(
                t,
                Token::Newline | Token::Rem | Token::Colon | Token::Else | Token::Eof
            )
        };
        let mut extra = Vec::new();
        let mut extra_slots = 0usize;
        while matches!(self.peek(), Token::Comma) && extra_slots < 3 {
            self.advance();
            extra_slots += 1;
            if !matches!(self.peek(), Token::Comma) && !ends(self.peek()) {
                extra.push(self.parse_expression()?);
            }
        }
        if matches!(self.peek(), Token::Comma) {
            return err("LOCATE takes at most five arguments");
        }
        if row.is_none() && col.is_none() && extra_slots == 0 {
            return err("LOCATE needs a row, a column, or both");
        }
        Ok(StmtKind::Locate { row, col, extra })
    }

    /// `COLOR fg, bg`, `COLOR fg`, `COLOR , bg`.
    pub(super) fn parse_color(&mut self) -> PResult<StmtKind> {
        self.advance(); // consume COLOR
        let (fg, bg) = self.parse_two_optional_args()?;
        if fg.is_none() && bg.is_none() {
            return err("COLOR needs a foreground, a background, or both");
        }
        // GW-BASIC's third argument is the border colour, which a terminal has
        // no equivalent for.
        if matches!(self.peek(), Token::Comma) {
            return err("COLOR takes a foreground and a background; a terminal has no border");
        }
        Ok(StmtKind::Color { fg, bg })
    }

    /// `a, b` where either side may be left out -- the shape LOCATE and COLOR
    /// share.
    pub(super) fn parse_two_optional_args(&mut self) -> PResult<(Option<Expr>, Option<Expr>)> {
        let ends = |t: &Token| {
            matches!(
                t,
                Token::Newline | Token::Rem | Token::Colon | Token::Else | Token::Eof
            )
        };
        let first = if matches!(self.peek(), Token::Comma) || ends(self.peek()) {
            None
        } else {
            Some(self.parse_expression()?)
        };
        let second = if matches!(self.peek(), Token::Comma) {
            self.advance();
            if matches!(self.peek(), Token::Comma) || ends(self.peek()) {
                None
            } else {
                Some(self.parse_expression()?)
            }
        } else {
            None
        };
        Ok((first, second))
    }

    /// Parse a file number: `#` followed by any numeric expression.
    ///
    /// GW-BASIC allows an expression here; only a literal used to be accepted,
    /// so `OPEN ... AS #F%` was a parse error.
    pub(super) fn parse_file_number(&mut self) -> PResult<Expr> {
        self.expect(Token::Hash)?;
        self.parse_expression()
    }

    /// A file number where GW-BASIC makes the `#` optional: OPEN's `AS n`,
    /// CLOSE, FIELD, GET, PUT, LOCK and UNLOCK. PRINT # and its kin need it,
    /// since without it the number would be something to print.
    pub(super) fn parse_file_number_hash_optional(&mut self) -> PResult<Expr> {
        if matches!(self.peek(), Token::Hash) {
            self.advance();
        }
        self.parse_expression()
    }

    /// GW-BASIC's other OPEN: `OPEN mode, [#]n, file [, reclen]`, the mode
    /// a string whose first letter is O, I, A or R. The mode string and the
    /// comma after it are already consumed.
    pub(super) fn parse_open_short(&mut self, mode: Expr) -> PResult<StmtKind> {
        let Expr::Literal(Literal::String(m)) = &mode else {
            return err("OPEN's mode must be written as a string: \"O\", \"I\", \"A\" or \"R\"");
        };
        let mode = match m
            .trim_start()
            .chars()
            .next()
            .map(|c| c.to_ascii_uppercase())
        {
            Some('O') => FileMode::Output,
            Some('I') => FileMode::Input,
            Some('A') => FileMode::Append,
            Some('R') => FileMode::Random,
            Some('B') => FileMode::Binary,
            _ => return err(format!("OPEN mode \"{}\" is not O, I, A, R or B", m)),
        };
        let file_num = self.parse_file_number_hash_optional()?;
        self.expect(Token::Comma)?;
        let filename = self.parse_expression()?;
        // The record length. For a sequential file GW-BASIC took it as a
        // buffer size, which means nothing here, so it is ignored there.
        let reclen = if matches!(self.peek(), Token::Comma) {
            self.advance();
            Some(self.parse_expression()?)
        } else {
            None
        };
        Ok(StmtKind::Open {
            filename,
            reclen: reclen.filter(|_| mode == FileMode::Random),
            mode,
            file_num,
        })
    }

    pub(super) fn parse_open(&mut self) -> PResult<StmtKind> {
        self.advance(); // consume OPEN

        // Parse filename expression
        let filename = self.parse_expression()?;
        if matches!(self.peek(), Token::Comma) {
            self.advance();
            return self.parse_open_short(filename);
        }

        // `OPEN file AS #n` omits `FOR mode` and defaults to RANDOM.
        let mode = if matches!(self.peek(), Token::As) {
            FileMode::Random
        } else {
            self.expect(Token::For)?;

            // Parse mode (INPUT, OUTPUT, APPEND, RANDOM, BINARY)
            match self.peek() {
                Token::Input => {
                    self.advance();
                    FileMode::Input
                }
                Token::Output => {
                    self.advance();
                    FileMode::Output
                }
                Token::Append => {
                    self.advance();
                    FileMode::Append
                }
                Token::Ident(n) if n.eq_ignore_ascii_case("RANDOM") => {
                    self.advance();
                    FileMode::Random
                }
                Token::Ident(n) if n.eq_ignore_ascii_case("BINARY") => {
                    self.advance();
                    FileMode::Binary
                }
                tok => {
                    let tok = tok.clone();
                    return err(format!(
                        "expected INPUT, OUTPUT, APPEND, RANDOM or BINARY, got {}",
                        describe_token(&tok)
                    ));
                }
            }
        };

        // Expect AS
        self.expect(Token::As)?;

        let file_num = self.parse_file_number_hash_optional()?;

        // `LEN = n` sets the record length. LEN is the string function's name
        // everywhere else, so it is matched here as an identifier rather than
        // reserved.
        let reclen = match self.peek() {
            Token::Ident(n) if n.eq_ignore_ascii_case("LEN") => {
                self.advance();
                self.expect(Token::Eq)?;
                Some(self.parse_expression()?)
            }
            _ => None,
        };

        if reclen.is_some() && mode != FileMode::Random {
            return err("LEN = applies only to OPEN ... FOR RANDOM");
        }

        Ok(StmtKind::Open {
            filename,
            mode,
            file_num,
            reclen,
        })
    }

    /// `FIELD #n, width AS var$ [, width AS var$]...`
    pub(super) fn parse_field(&mut self) -> PResult<StmtKind> {
        self.advance(); // consume FIELD
        let file_num = self.parse_file_number_hash_optional()?;
        self.expect(Token::Comma)?;

        let mut fields = Vec::new();
        loop {
            let width = self.parse_expression()?;
            self.expect(Token::As)?;
            let target = self.parse_lvalue()?;
            fields.push(FieldSlice { width, target });
            if matches!(self.peek(), Token::Comma) {
                self.advance();
            } else {
                break;
            }
        }

        Ok(StmtKind::Field { file_num, fields })
    }

    /// `LSET v$ = expr` / `RSET v$ = expr`
    pub(super) fn parse_set_field(&mut self, right: bool) -> PResult<StmtKind> {
        self.advance(); // consume LSET or RSET
        let target = self.parse_lvalue()?;
        self.expect(Token::Eq)?;
        let value = self.parse_expression()?;
        Ok(StmtKind::SetField {
            target,
            value,
            right,
        })
    }

    /// `GET #n[, record][, var]` / `PUT #n[, record][, var]`
    pub(super) fn parse_get_put(&mut self, is_put: bool) -> PResult<StmtKind> {
        self.advance(); // consume GET or PUT
        let file_num = self.parse_file_number_hash_optional()?;
        let mut record = None;
        let mut target = None;
        if matches!(self.peek(), Token::Comma) {
            self.advance();
            if matches!(self.peek(), Token::Comma) {
                // `GET #1, , var`: omitted record/byte position, explicit target.
                self.advance();
                target = Some(self.parse_lvalue()?);
            } else if !matches!(
                self.peek(),
                Token::Newline | Token::Rem | Token::Colon | Token::Else | Token::Eof
            ) {
                record = Some(self.parse_expression()?);
                if matches!(self.peek(), Token::Comma) {
                    self.advance();
                    if !matches!(
                        self.peek(),
                        Token::Newline | Token::Rem | Token::Colon | Token::Else | Token::Eof
                    ) {
                        target = Some(self.parse_lvalue()?);
                    }
                }
            }
        }
        Ok(StmtKind::GetPut {
            file_num,
            record,
            target,
            is_put,
        })
    }

    /// `SEEK #n, pos`
    pub(super) fn parse_seek(&mut self) -> PResult<StmtKind> {
        self.advance(); // consume SEEK
        let file_num = self.parse_file_number_hash_optional()?;
        self.expect(Token::Comma)?;
        let pos = self.parse_expression()?;
        Ok(StmtKind::Seek { file_num, pos })
    }

    /// `LOCK #n[, start [TO end]]` / `UNLOCK #n[, start [TO end]]`
    pub(super) fn parse_lock(&mut self, is_unlock: bool) -> PResult<StmtKind> {
        self.advance(); // consume LOCK or UNLOCK
        let file_num = self.parse_file_number_hash_optional()?;
        let range = if matches!(self.peek(), Token::Comma) {
            self.advance();
            let start = self.parse_expression()?;
            let end = if matches!(self.peek(), Token::To) {
                self.advance();
                Some(self.parse_expression()?)
            } else {
                None
            };
            Some((start, end))
        } else {
            None
        };
        Ok(StmtKind::Lock {
            file_num,
            range,
            is_unlock,
        })
    }

    /// `WIDTH w` or `WIDTH #n, w`. GW-BASIC's device forms (`WIDTH "LPT1:",
    /// w`) name devices this compiler does not have.
    pub(super) fn parse_width(&mut self) -> PResult<StmtKind> {
        self.advance(); // consume WIDTH
        if matches!(self.peek(), Token::String(_)) {
            return err("WIDTH for a device is not supported; WIDTH w or WIDTH #n, w");
        }
        let file_num = if matches!(self.peek(), Token::Hash) {
            let n = self.parse_file_number()?;
            self.expect(Token::Comma)?;
            Some(n)
        } else {
            None
        };
        let width = self.parse_expression()?;
        Ok(StmtKind::Width { file_num, width })
    }

    pub(super) fn parse_close(&mut self) -> PResult<StmtKind> {
        self.advance(); // consume CLOSE

        // Bare CLOSE closes every open file; otherwise a list, each `#`
        // optional, as in GW-BASIC.
        let mut file_nums = Vec::new();
        if !matches!(
            self.peek(),
            Token::Newline | Token::Rem | Token::Colon | Token::Eof | Token::Else
        ) {
            loop {
                file_nums.push(self.parse_file_number_hash_optional()?);
                if !matches!(self.peek(), Token::Comma) {
                    break;
                }
                self.advance();
            }
        }

        Ok(StmtKind::Close(file_nums))
    }

    pub(super) fn parse_kill(&mut self) -> PResult<StmtKind> {
        self.advance(); // consume KILL
        Ok(StmtKind::Kill(self.parse_expression()?))
    }

    pub(super) fn parse_name(&mut self) -> PResult<StmtKind> {
        self.advance(); // consume NAME
        let old = self.parse_expression()?;
        self.expect(Token::As)?;
        let new = self.parse_expression()?;
        Ok(StmtKind::Name { old, new })
    }

    pub(super) fn parse_mkdir(&mut self) -> PResult<StmtKind> {
        self.advance(); // consume MKDIR
        Ok(StmtKind::Mkdir(self.parse_expression()?))
    }

    pub(super) fn parse_rmdir(&mut self) -> PResult<StmtKind> {
        self.advance(); // consume RMDIR
        Ok(StmtKind::Rmdir(self.parse_expression()?))
    }

    pub(super) fn parse_chdir(&mut self) -> PResult<StmtKind> {
        self.advance(); // consume CHDIR
        Ok(StmtKind::Chdir(self.parse_expression()?))
    }

    pub(super) fn parse_environ(&mut self) -> PResult<StmtKind> {
        self.advance(); // consume ENVIRON
        Ok(StmtKind::Environ(self.parse_expression()?))
    }

    pub(super) fn parse_shell(&mut self) -> PResult<StmtKind> {
        self.advance(); // consume SHELL
        let cmd = if matches!(
            self.peek(),
            Token::Newline | Token::Rem | Token::Colon | Token::Else | Token::Eof
        ) {
            None
        } else {
            Some(self.parse_expression()?)
        };
        Ok(StmtKind::Shell(cmd))
    }

    pub(super) fn parse_sleep(&mut self) -> PResult<StmtKind> {
        self.advance(); // consume SLEEP
        let secs = if matches!(
            self.peek(),
            Token::Newline | Token::Rem | Token::Colon | Token::Else | Token::Eof
        ) {
            None
        } else {
            Some(self.parse_expression()?)
        };
        Ok(StmtKind::Sleep(secs))
    }
}
