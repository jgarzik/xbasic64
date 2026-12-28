//! Console and file statements: PRINT, WRITE, INPUT, OPEN and the rest

// Copyright (c) 2025-2026 Jeff Garzik
// SPDX-License-Identifier: MIT

use super::*;

impl FnGen<'_> {
    /// A file number as an i64. A literal is taken as written -- sema has
    /// checked it -- and anything else is checked against the handle
    /// table's slots.
    pub(super) fn file_num(&mut self, e: &Expr) -> Value {
        if let Expr::Literal(Literal::Integer(n)) = e {
            return self.iconst(types::I64, *n);
        }
        let n = self.gen_i64(e);
        self.file_num_check(n);
        n
    }

    /// A record number, length or width: a LONG, not checked as a file
    /// number.
    fn long_arg(&mut self, e: &Expr) -> Value {
        if let Expr::Literal(Literal::Integer(n)) = e {
            return self.iconst(types::I64, *n);
        }
        self.gen_i64(e)
    }

    /// Where a PRINT writes: a file number, or the console.
    fn sink(&mut self, file_num: Option<&Expr>) -> Value {
        match file_num {
            Some(e) => self.file_num(e),
            None => self.iconst(types::I64, CONSOLE),
        }
    }

    /// An optional LOCATE/COLOR argument, range checked, or -1 when omitted:
    /// the runtime then leaves that setting as it was.
    fn optional_arg(&mut self, arg: Option<&Expr>, min: i64, max: Option<i64>) -> Value {
        match arg {
            Some(e) => {
                let n = self.gen_i64(e);
                self.check_range(n, min, max, RtError::Domain);
                n
            }
            None => self.iconst(types::I64, -1),
        }
    }

    pub(super) fn gen_io_stmt(&mut self, stmt: &Stmt) {
        match &stmt.kind {
            StmtKind::Print {
                file_num,
                items,
                newline,
                using: Some(fmt),
                ..
            } => {
                let sink = self.sink(file_num.as_ref());
                // The format is read at run time, as the statement runs.
                let (fp, fl) = self.gen_expr(fmt).str();
                self.call_rt("_rt_using_start", &[sink, fp, fl]);
                self.using_depth += 1;
                for item in items {
                    let PrintItem::Expr(value) = item else {
                        continue;
                    };
                    if self.expr_type(value) == DataType::String {
                        let (p, l) = self.gen_expr(value).str();
                        self.call_rt("_rt_using_str", &[p, l]);
                    } else {
                        let x = self.gen_double(value);
                        self.call_rt("_rt_using_num", &[x]);
                    }
                }
                self.using_depth -= 1;
                self.call_rt("_rt_using_end", &[]);
                if *newline {
                    self.call_rt("_rt_file_print_newline", &[sink]);
                }
            }

            StmtKind::Print {
                file_num,
                items,
                newline,
                write,
                ..
            } => {
                let sink = self.sink(file_num.as_ref());
                let mut first = true;
                for item in items {
                    match item {
                        PrintItem::Expr(expr) => {
                            // WRITE separates values with commas and quotes
                            // strings; PRINT emits them bare.
                            if *write {
                                if !first {
                                    let comma = self.iconst(types::I64, i64::from(b','));
                                    self.call_rt("_rt_file_print_char", &[sink, comma]);
                                }
                                self.gen_write_expr(expr, sink);
                            } else {
                                self.gen_print_expr(expr, sink, true);
                            }
                            first = false;
                        }
                        PrintItem::Tab => {
                            // For WRITE the comma is only a separator.
                            if !*write {
                                self.call_rt("_rt_print_zone", &[sink]);
                            }
                        }
                        PrintItem::Empty => {}
                    }
                }
                if *newline {
                    self.call_rt("_rt_file_print_newline", &[sink]);
                }
            }

            StmtKind::Input {
                prompt,
                query,
                vars,
                file_num,
            } => {
                if let Some(e) = file_num {
                    let f = self.file_num(e);
                    for var in vars {
                        let v = if self.expr_type(&Self::lvalue_expr(var)) == DataType::String {
                            let r = self.call_rt("_rt_file_input_string", &[f]);
                            Val::Str(r[0], r[1])
                        } else {
                            let r = self.call_rt("_rt_file_input_number", &[f]);
                            Val::Num(DataType::Double, r[0])
                        };
                        self.store_lvalue(var, v);
                    }
                    return;
                }

                // The question mark is part of the prompt text.
                let text = match (prompt.as_deref(), query) {
                    (Some(p), true) => Some(format!("{}? ", p)),
                    (Some(p), false) => Some(p.to_string()),
                    (None, true) => Some("? ".to_string()),
                    (None, false) => None,
                };
                // The console form reads and checks one whole line for the
                // statement, then hands the values out one by one. It needs
                // each variable's type for that.
                let types_str: String = vars
                    .iter()
                    .map(|v| match self.expr_type(&Self::lvalue_expr(v)) {
                        DataType::String => '$',
                        DataType::Integer => 'I',
                        DataType::Long => 'L',
                        DataType::Single => 'S',
                        DataType::Double => 'D',
                    })
                    .collect();
                let (pp, pl) = match &text {
                    Some(t) => self.str_literal(t),
                    None => {
                        let z = self.iconst(types::I64, 0);
                        (z, z)
                    }
                };
                let (tp, _) = self.str_literal(&types_str);
                let n = self.iconst(types::I64, vars.len() as i64);
                self.call_rt("_rt_input_line", &[pp, pl, tp, n]);
                for (i, var) in vars.iter().enumerate() {
                    let idx = self.iconst(types::I64, i as i64);
                    let v = if self.expr_type(&Self::lvalue_expr(var)) == DataType::String {
                        let r = self.call_rt("_rt_input_field_str", &[idx]);
                        Val::Str(r[0], r[1])
                    } else {
                        let r = self.call_rt("_rt_input_field_num", &[idx]);
                        Val::Num(DataType::Double, r[0])
                    };
                    self.store_lvalue(var, v);
                }
            }

            StmtKind::LineInput {
                prompt,
                var,
                file_num,
            } => {
                if let Some(p) = prompt {
                    let console = self.iconst(types::I64, CONSOLE);
                    let (pp, pl) = self.str_literal(p);
                    self.call_rt("_rt_file_print_string", &[console, pp, pl]);
                }
                let r = match file_num {
                    Some(e) => {
                        let f = self.file_num(e);
                        self.call_rt("_rt_file_line_input", &[f])
                    }
                    None => self.call_rt("_rt_input_string", &[]),
                };
                self.store_lvalue(var, Val::Str(r[0], r[1]));
            }

            StmtKind::Open {
                filename,
                mode,
                file_num,
                reclen,
            } => {
                let f = self.file_num(file_num);
                let rec = match (mode, reclen) {
                    (FileMode::Random, None) => Some(self.iconst(types::I64, DEFAULT_RECLEN)),
                    (FileMode::Random, Some(e)) => Some(self.long_arg(e)),
                    _ => None,
                };
                let (np, nl) = self.gen_expr(filename).str();
                match rec {
                    Some(r) => {
                        self.call_rt("_rt_file_open_random", &[np, nl, f, r]);
                    }
                    None => {
                        let m = match mode {
                            FileMode::Input => 0,
                            FileMode::Output => 1,
                            FileMode::Append => 2,
                            FileMode::Binary => 4,
                            FileMode::Random => unreachable!("taken above"),
                        };
                        let m = self.iconst(types::I64, m);
                        self.call_rt("_rt_file_open", &[np, nl, m, f]);
                    }
                }
            }

            // Bare CLOSE closes every open file.
            StmtKind::Close(nums) if nums.is_empty() => {
                self.call_rt("_rt_file_close_all", &[]);
            }
            StmtKind::Close(nums) => {
                for e in nums {
                    let f = self.file_num(e);
                    self.call_rt("_rt_file_close", &[f]);
                }
            }

            // WIDTH: 1 to 255 columns, 255 meaning no limit.
            StmtKind::Width { file_num, width } => {
                let f = self.sink(file_num.as_ref());
                let w = self.gen_i64(width);
                self.check_range(w, 1, Some(255), RtError::Domain);
                self.call_rt("_rt_width", &[f, w]);
            }

            StmtKind::Field { file_num, fields } => {
                // Each clause binds its variable to (buffer + offset, width)
                // without copying, so it aliases the record buffer.
                let f = self.file_num(file_num);
                self.call_rt("_rt_field_reset", &[f]);
                for fs in fields {
                    let w = self.long_arg(&fs.width);
                    let r = self.call_rt("_rt_field_next", &[f, w]);
                    self.bind_alias(&fs.target, r[0], r[1]);
                }
            }

            StmtKind::SetField {
                target,
                value,
                right,
            } => {
                // LSET/RSET write *through* the target's existing buffer.
                // Always go through `in_place_str` so an unassigned
                // fixed-length string gets its own buffer first instead of
                // overwriting the shared `_fixed_nuls`.
                let subs = self.target_subs(target);
                let (sp, sl) = self.gen_expr(value).str();
                let (dp, dl) = self.in_place_str(target, subs.as_deref());
                let f = if *right { "_rt_rset" } else { "_rt_lset" };
                self.call_rt(f, &[dp, dl, sp, sl]);
            }

            StmtKind::GetPut {
                file_num,
                record,
                target,
                is_put,
            } => {
                let f = self.file_num(file_num);
                // Record/byte 0 means "the one after the last".
                let r = match record {
                    Some(e) => self.long_arg(e),
                    None => self.iconst(types::I64, 0),
                };
                let line = self.iconst(types::I64, i64::from(self.report_line()));
                if let Some(lv) = target {
                    self.gen_get_put_var(f, r, lv, *is_put, line);
                } else {
                    let h = if *is_put {
                        "_rt_file_put"
                    } else {
                        "_rt_file_get"
                    };
                    self.call_rt(h, &[f, r, line]);
                }
            }

            StmtKind::Seek { file_num, pos } => {
                let f = self.file_num(file_num);
                let p = self.long_arg(pos);
                let line = self.iconst(types::I64, i64::from(self.report_line()));
                self.call_rt("_rt_file_seek_set", &[f, p, line]);
            }

            StmtKind::Lock {
                file_num,
                range,
                is_unlock,
            } => {
                let f = self.file_num(file_num);
                // A missing range is the whole file, first record 0.
                let (s, e) = match range {
                    Some((s, e)) => {
                        let s = self.long_arg(s);
                        let e = match e {
                            Some(e) => self.long_arg(e),
                            // `LOCK #1, 5` locks exactly record 5.
                            None => s,
                        };
                        (s, e)
                    }
                    None => {
                        let z = self.iconst(types::I64, 0);
                        (z, z)
                    }
                };
                let line = self.iconst(types::I64, i64::from(self.report_line()));
                let h = if *is_unlock { "_rt_unlock" } else { "_rt_lock" };
                self.call_rt(h, &[f, s, e, line]);
            }

            StmtKind::Locate { row, col, extra } => {
                let r = self.optional_arg(row.as_ref(), 1, None);
                let c = self.optional_arg(col.as_ref(), 1, None);
                for e in extra {
                    let _ = self.gen_i64(e);
                }
                if row.is_some() || col.is_some() {
                    self.call_rt("_rt_locate", &[r, c]);
                }
            }

            StmtKind::Color { fg, bg } => {
                let f = self.optional_arg(fg.as_ref(), 0, Some(31));
                let b = self.optional_arg(bg.as_ref(), 0, Some(15));
                self.call_rt("_rt_color", &[f, b]);
            }

            StmtKind::Cls(mode) => {
                if let Some(e) = mode {
                    let m = self.gen_i64(e);
                    self.check_range(m, 0, Some(2), RtError::Domain);
                }
                self.call_rt("_rt_cls", &[]);
            }
            StmtKind::Beep => {
                self.call_rt("_rt_beep", &[]);
            }
            StmtKind::Kill(p) => {
                let (ptr, len) = self.gen_expr(p).str();
                self.call_rt("_rt_kill", &[ptr, len]);
            }
            StmtKind::Name { old, new } => {
                let (op, ol) = self.gen_expr(old).str();
                let (np, nl) = self.gen_expr(new).str();
                self.call_rt("_rt_name", &[op, ol, np, nl]);
            }
            StmtKind::Mkdir(p) => {
                let (ptr, len) = self.gen_expr(p).str();
                self.call_rt("_rt_mkdir", &[ptr, len]);
            }
            StmtKind::Rmdir(p) => {
                let (ptr, len) = self.gen_expr(p).str();
                self.call_rt("_rt_rmdir", &[ptr, len]);
            }
            StmtKind::Chdir(p) => {
                let (ptr, len) = self.gen_expr(p).str();
                self.call_rt("_rt_chdir", &[ptr, len]);
            }
            StmtKind::Environ(s) => {
                let (ptr, len) = self.gen_expr(s).str();
                self.call_rt("_rt_environ_set", &[ptr, len]);
            }
            StmtKind::Shell(cmd) => {
                let (ptr, len) = match cmd {
                    Some(e) => self.gen_expr(e).str(),
                    None => {
                        let z = self.iconst(types::I64, 0);
                        (z, z)
                    }
                };
                self.call_rt("_rt_shell", &[ptr, len]);
            }
            StmtKind::Sleep(secs) => {
                let s = match secs {
                    Some(e) => self.gen_i64(e),
                    None => self.iconst(types::I64, 0),
                };
                self.call_rt("_rt_sleep", &[s]);
            }
            _ => unreachable!("not an I/O statement"),
        }
    }

    /// One WRITE value: strings quoted, numbers bare.
    fn gen_write_expr(&mut self, expr: &Expr, sink: Value) {
        if self.expr_type(expr) == DataType::String {
            let q = self.iconst(types::I64, i64::from(b'"'));
            self.call_rt("_rt_file_print_char", &[sink, q]);
            self.gen_print_expr(expr, sink, false);
            let q = self.iconst(types::I64, i64::from(b'"'));
            self.call_rt("_rt_file_print_char", &[sink, q]);
        } else {
            self.gen_print_expr(expr, sink, false);
        }
    }

    /// Write one PRINT item to `sink`. `padded` gives a number the spacing
    /// PRINT gives it; WRITE passes false.
    fn gen_print_expr(&mut self, expr: &Expr, sink: Value, padded: bool) {
        // TAB() and SPC() position the cursor rather than producing a value.
        if let Expr::FnCall { name, args } = expr {
            let upper = name.to_uppercase();
            if (upper == "TAB" || upper == "SPC") && !self.cg.symbols.procs.contains_key(&upper) {
                self.gen_print_position(&upper, &args[0], sink);
                return;
            }
        }
        let ty = self.expr_type(expr);
        if ty == DataType::String {
            let (p, l) = self.gen_expr(expr).str();
            self.call_rt("_rt_file_print_string", &[sink, p, l]);
        } else {
            // A SINGLE prints with its own digits.
            let x = self.gen_double(expr);
            let h = match (ty == DataType::Single, padded) {
                (true, true) => "_rt_print_number_single",
                (true, false) => "_rt_file_print_single",
                (false, true) => "_rt_print_number",
                (false, false) => "_rt_file_print_float",
            };
            self.call_rt(h, &[sink, x]);
        }
    }

    /// `TAB(n)` / `SPC(n)`: move the write position within `sink`.
    pub(super) fn gen_print_position(&mut self, name: &str, arg: &Expr, sink: Value) {
        let n = self.gen_i64(arg);
        let h = if name == "TAB" {
            "_rt_file_print_tab"
        } else {
            "_rt_file_print_spc"
        };
        self.call_rt(h, &[sink, n]);
    }

    /// Direct variable/record `GET #n, [pos], var` or `PUT #n, [pos], var`
    /// using QuickBASIC's packed little-endian binary layout.
    fn gen_get_put_var(
        &mut self,
        file: Value,
        rec: Value,
        target: &LValue,
        is_put: bool,
        line: Value,
    ) {
        let expr = Self::lvalue_expr(target);
        if let Some(rec_ty) = self.record_type_of(&expr) {
            // Stage small records on the stack and large ones on the heap so
            // multi-megabyte TYPE records never overflow the thread stack.
            const STACK_RECORD_LIMIT: usize = 4096;
            let size = self.cg.symbols.packed_size(&rec_ty);
            let buf_ptr = if size <= STACK_RECORD_LIMIT {
                let slot_bytes = (size as u32).next_multiple_of(8).max(8);
                let buf = self.stack_slot(slot_bytes);
                self.addr(Loc::Stack(buf, 0))
            } else {
                let one = self.iconst(types::I64, 1);
                let alloc_bytes = self.iconst(types::I64, size as i64);
                let p = self.call("calloc", &[one, alloc_bytes])[0];
                if self.cg.opts.checks {
                    let null = self.b.ins().icmp_imm_s(IntCC::Equal, p, 0);
                    self.raise_if(null, RtError::OutOfMemory);
                }
                self.temps.push(p);
                p
            };
            let len_v = self.iconst(types::I64, size as i64);
            let rec_ptr = self.record_addr(&expr).expect("sema checked record target");
            let rec_loc = Loc::Ptr(rec_ptr, 0);
            if is_put {
                let mut off = 0i32;
                self.pack_record(rec_loc, &rec_ty, buf_ptr, &mut off);
                self.call_rt("_rt_file_write_bytes", &[file, rec, buf_ptr, len_v, line]);
            } else {
                self.call_rt("_rt_file_read_bytes", &[file, rec, buf_ptr, len_v, line]);
                let mut off = 0i32;
                self.unpack_record(rec_loc, &rec_ty, buf_ptr, &mut off);
            }
            return;
        }

        let place = self.lvalue_place(target);
        match place {
            Place::Mem(loc, TypeRef::FixedString(0)) => {
                // Variable-length string: PUT writes LEN(s$) bytes; GET reads
                // LEN(s$) bytes into a fresh buffer owned by the slot.
                let (p, l) = self.load_str(loc);
                if is_put {
                    self.call_rt("_rt_file_write_bytes", &[file, rec, p, l, line]);
                } else {
                    let fresh = self.call_rt("_rt_space", &[l]);
                    self.call_rt("_rt_file_read_bytes", &[file, rec, fresh[0], l, line]);
                    self.assign_str(loc, Val::Str(fresh[0], l));
                }
            }
            Place::Mem(loc, TypeRef::FixedString(w)) => {
                let len_v = self.iconst(types::I64, w as i64);
                if is_put {
                    let (p, _) = self.load_typed(loc, &TypeRef::FixedString(w)).str();
                    self.call_rt("_rt_file_write_bytes", &[file, rec, p, len_v, line]);
                } else {
                    self.own_fixed(loc, w);
                    let (p, _) = self.load_str(loc);
                    self.call_rt("_rt_file_read_bytes", &[file, rec, p, len_v, line]);
                }
            }
            place => {
                let dt = match &place {
                    Place::Var(_, t) => *t,
                    Place::Mem(_, t) => DataType::from_type_ref(t),
                };
                let size = self.cg.symbols.packed_size(&storage::type_ref_of(dt)) as i64;
                let buf = self.stack_slot(8);
                let buf_ptr = self.addr(Loc::Stack(buf, 0));
                let len_v = self.iconst(types::I64, size);
                let flags = MemFlagsData::trusted();
                if is_put {
                    let v = self.load_place(&place).num();
                    match dt {
                        DataType::Integer => {
                            self.b.ins().istore16(flags, v, buf_ptr, 0);
                        }
                        DataType::Long | DataType::Single | DataType::Double => {
                            self.b.ins().store(flags, v, buf_ptr, 0);
                        }
                        DataType::String => unreachable!("handled above"),
                    }
                    self.call_rt("_rt_file_write_bytes", &[file, rec, buf_ptr, len_v, line]);
                } else {
                    self.call_rt("_rt_file_read_bytes", &[file, rec, buf_ptr, len_v, line]);
                    let v = match dt {
                        DataType::Integer => self.b.ins().sload16(types::I32, flags, buf_ptr, 0),
                        DataType::Long => self.b.ins().load(types::I32, flags, buf_ptr, 0),
                        DataType::Single => self.b.ins().load(types::F32, flags, buf_ptr, 0),
                        DataType::Double => self.b.ins().load(types::F64, flags, buf_ptr, 0),
                        DataType::String => unreachable!("handled above"),
                    };
                    self.store_place(&place, Val::Num(dt, v));
                }
            }
        }
    }

    /// Pack a `TYPE` record from `src` into contiguous little-endian bytes at
    /// `buf_ptr + *off`.
    fn pack_record(&mut self, src: Loc, ty: &TypeRef, buf_ptr: Value, off: &mut i32) {
        // Packed fields can land at unaligned byte offsets (e.g. a DOUBLE
        // after an INTEGER), so do not mark these accesses aligned.
        let flags = MemFlagsData::new().with_notrap();
        match ty {
            TypeRef::Integer => {
                let v = self.load_val(DataType::Integer, src).num();
                self.b.ins().istore16(flags, v, buf_ptr, *off);
                *off += 2;
            }
            TypeRef::Long => {
                let v = self.load_val(DataType::Long, src).num();
                self.b.ins().store(flags, v, buf_ptr, *off);
                *off += 4;
            }
            TypeRef::Single => {
                let v = self.load_val(DataType::Single, src).num();
                self.b.ins().store(flags, v, buf_ptr, *off);
                *off += 4;
            }
            TypeRef::Double => {
                let v = self.load_val(DataType::Double, src).num();
                self.b.ins().store(flags, v, buf_ptr, *off);
                *off += 8;
            }
            TypeRef::FixedString(w) => {
                let (p, _) = self.load_typed(src, &TypeRef::FixedString(*w)).str();
                let dst = self.b.ins().iadd_imm_s(buf_ptr, i64::from(*off));
                let n = self.iconst(types::I64, *w as i64);
                self.call("memcpy", &[dst, p, n]);
                *off += *w as i32;
            }
            TypeRef::Record(name) => {
                let fields: Vec<(i32, TypeRef)> = self
                    .cg
                    .symbols
                    .records
                    .get(crate::lexer::normalized(name))
                    .map(|r| {
                        r.fields
                            .iter()
                            .map(|(_, f)| (f.word, f.ty.clone()))
                            .collect()
                    })
                    .unwrap_or_default();
                for (word, fty) in fields {
                    self.pack_record(src.offset(8 * word), &fty, buf_ptr, off);
                }
            }
        }
    }

    /// Unpack contiguous little-endian bytes at `buf_ptr + *off` into a `TYPE`
    /// record at `dst`.
    fn unpack_record(&mut self, dst: Loc, ty: &TypeRef, buf_ptr: Value, off: &mut i32) {
        // Packed fields can land at unaligned byte offsets; keep notrap only.
        let flags = MemFlagsData::new().with_notrap();
        match ty {
            TypeRef::Integer => {
                let v = self.b.ins().sload16(types::I32, flags, buf_ptr, *off);
                self.store_num(DataType::Integer, v, dst);
                *off += 2;
            }
            TypeRef::Long => {
                let v = self.b.ins().load(types::I32, flags, buf_ptr, *off);
                self.store_num(DataType::Long, v, dst);
                *off += 4;
            }
            TypeRef::Single => {
                let v = self.b.ins().load(types::F32, flags, buf_ptr, *off);
                self.store_num(DataType::Single, v, dst);
                *off += 4;
            }
            TypeRef::Double => {
                let v = self.b.ins().load(types::F64, flags, buf_ptr, *off);
                self.store_num(DataType::Double, v, dst);
                *off += 8;
            }
            TypeRef::FixedString(w) => {
                let p = self.b.ins().iadd_imm_s(buf_ptr, i64::from(*off));
                let l = self.iconst(types::I64, *w as i64);
                // Explicitly duplicate out of the staging buffer so `assign_str`
                // can never take ownership of `buf_ptr` when `*off == 0`.
                let dup = self.call_rt("_rt_strdup", &[p, l]);
                self.assign_str(dst, Val::Str(dup[0], dup[1]));
                *off += *w as i32;
            }
            TypeRef::Record(name) => {
                let fields: Vec<(i32, TypeRef)> = self
                    .cg
                    .symbols
                    .records
                    .get(crate::lexer::normalized(name))
                    .map(|r| {
                        r.fields
                            .iter()
                            .map(|(_, f)| (f.word, f.ty.clone()))
                            .collect()
                    })
                    .unwrap_or_default();
                for (word, fty) in fields {
                    self.unpack_record(dst.offset(8 * word), &fty, buf_ptr, off);
                }
            }
        }
    }
}
