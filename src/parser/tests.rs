//! Parser unit tests

// Copyright (c) 2025-2026 Jeff Garzik
// SPDX-License-Identifier: MIT

use super::*;
use crate::lexer::Lexer;

/// Parse, joining any errors so these tests keep their `Result<_, String>`
/// shape now that the parser reports every error it finds rather than one.
fn parse(input: &str) -> Result<Program, String> {
    let mut lexer = Lexer::new(input);
    let tokens = lexer.tokenize()?;
    let lines = lexer.line_map().to_vec();
    let mut parser = Parser::new(tokens, lines);
    parser.parse().map_err(|errors| {
        errors
            .iter()
            .map(|e| e.to_string())
            .collect::<Vec<_>>()
            .join("; ")
    })
}

// Label Tests

#[test]
fn test_label() {
    let prog = parse("10 PRINT X").unwrap();
    assert_eq!(prog.statements.len(), 2);
    if let StmtKind::Label(n) = &prog.statements[0].kind {
        assert_eq!(*n, 10);
    } else {
        panic!("Expected Label");
    }
}

#[test]
fn test_multiple_labels() {
    let prog = parse("10 X = 1\n20 Y = 2\n30 END").unwrap();
    assert_eq!(prog.statements.len(), 6); // 3 labels + 3 statements
    assert!(matches!(&prog.statements[0].kind, StmtKind::Label(10)));
    assert!(matches!(&prog.statements[2].kind, StmtKind::Label(20)));
    assert!(matches!(&prog.statements[4].kind, StmtKind::Label(30)));
}

// Let Tests

#[test]
fn test_let_simple() {
    let prog = parse("X = 42").unwrap();
    assert_eq!(prog.statements.len(), 1);
    if let StmtKind::Let {
        name,
        indices,
        value,
    } = &prog.statements[0].kind
    {
        assert_eq!(name, "X");
        assert!(indices.is_none());
        assert!(matches!(value, Expr::Literal(Literal::Integer(42))));
    } else {
        panic!("Expected Let");
    }
}

#[test]
fn test_let_with_keyword() {
    let prog = parse("LET X = 42").unwrap();
    assert_eq!(prog.statements.len(), 1);
    if let StmtKind::Let { name, .. } = &prog.statements[0].kind {
        assert_eq!(name, "X");
    } else {
        panic!("Expected Let");
    }
}

#[test]
fn test_let_array_assignment() {
    let prog = parse("A(5) = 100").unwrap();
    assert_eq!(prog.statements.len(), 1);
    if let StmtKind::Let {
        name,
        indices,
        value,
    } = &prog.statements[0].kind
    {
        assert_eq!(name, "A");
        assert!(indices.is_some());
        let idx = indices.as_ref().unwrap();
        assert_eq!(idx.len(), 1);
        assert!(matches!(value, Expr::Literal(Literal::Integer(100))));
    } else {
        panic!("Expected Let with array");
    }
}

#[test]
fn test_let_expression() {
    let prog = parse("X = 1 + 2 * 3").unwrap();
    assert_eq!(prog.statements.len(), 1);
    if let StmtKind::Let { value, .. } = &prog.statements[0].kind {
        // Should be 1 + (2 * 3) due to precedence
        if let Expr::Binary { op, .. } = value {
            assert_eq!(*op, BinaryOp::Add);
        } else {
            panic!("Expected binary expression");
        }
    } else {
        panic!("Expected Let");
    }
}

// Print Tests

#[test]
fn test_print_string() {
    let prog = parse(r#"PRINT "Hello""#).unwrap();
    assert_eq!(prog.statements.len(), 1);
    if let StmtKind::Print { items, newline, .. } = &prog.statements[0].kind {
        assert_eq!(items.len(), 1);
        assert!(*newline);
    } else {
        panic!("Expected Print");
    }
}

#[test]
fn test_print_multiple_items() {
    let prog = parse(r#"PRINT "A"; B; C"#).unwrap();
    if let StmtKind::Print { items, .. } = &prog.statements[0].kind {
        assert_eq!(items.len(), 5); // "A", Empty, B, Empty, C
    } else {
        panic!("Expected Print");
    }
}

#[test]
fn test_print_with_tab() {
    let prog = parse(r#"PRINT A, B"#).unwrap();
    if let StmtKind::Print { items, .. } = &prog.statements[0].kind {
        assert!(items.iter().any(|i| matches!(i, PrintItem::Tab)));
    } else {
        panic!("Expected Print");
    }
}

#[test]
fn test_print_no_newline() {
    let prog = parse(r#"PRINT X;"#).unwrap();
    if let StmtKind::Print { newline, .. } = &prog.statements[0].kind {
        assert!(!*newline);
    } else {
        panic!("Expected Print");
    }
}

// Input Tests

#[test]
fn test_input_simple() {
    let prog = parse("INPUT X").unwrap();
    assert_eq!(prog.statements.len(), 1);
    if let StmtKind::Input { prompt, vars, .. } = &prog.statements[0].kind {
        assert!(prompt.is_none());
        assert_eq!(vars.len(), 1);
        assert_eq!(vars[0].name, "X");
    } else {
        panic!("Expected Input");
    }
}

#[test]
fn test_input_with_prompt() {
    let prog = parse(r#"INPUT "Enter value: ", X"#).unwrap();
    if let StmtKind::Input { prompt, vars, .. } = &prog.statements[0].kind {
        assert_eq!(prompt.as_ref().unwrap(), "Enter value: ");
        assert_eq!(vars[0].name, "X");
    } else {
        panic!("Expected Input");
    }
}

#[test]
fn test_input_multiple_vars() {
    let prog = parse("INPUT A, B, C").unwrap();
    if let StmtKind::Input { vars, .. } = &prog.statements[0].kind {
        assert_eq!(vars.len(), 3);
    } else {
        panic!("Expected Input");
    }
}

// LineInput Tests

#[test]
fn test_line_input_simple() {
    let prog = parse("LINE INPUT X$").unwrap();
    assert_eq!(prog.statements.len(), 1);
    if let StmtKind::LineInput { prompt, var, .. } = &prog.statements[0].kind {
        assert!(prompt.is_none());
        assert_eq!(var.name, "X$");
    } else {
        panic!("Expected LineInput");
    }
}

#[test]
fn test_line_input_with_prompt() {
    let prog = parse(r#"LINE INPUT "Name: ", NAME$"#).unwrap();
    if let StmtKind::LineInput { prompt, var, .. } = &prog.statements[0].kind {
        assert_eq!(prompt.as_ref().unwrap(), "Name: ");
        assert_eq!(var.name, "NAME$");
    } else {
        panic!("Expected LineInput");
    }
}

// If Tests

#[test]
fn test_if_single_line() {
    let prog = parse("IF X > 0 THEN PRINT X").unwrap();
    assert_eq!(prog.statements.len(), 1);
    if let StmtKind::If {
        condition,
        then_branch,
        else_branch,
    } = &prog.statements[0].kind
    {
        assert!(matches!(
            condition,
            Expr::Binary {
                op: BinaryOp::Gt,
                ..
            }
        ));
        assert_eq!(then_branch.len(), 1);
        assert!(else_branch.is_none());
    } else {
        panic!("Expected If");
    }
}

#[test]
fn test_if_single_line_with_else() {
    let prog = parse("IF X > 0 THEN PRINT X ELSE PRINT Y").unwrap();
    if let StmtKind::If {
        then_branch,
        else_branch,
        ..
    } = &prog.statements[0].kind
    {
        assert_eq!(then_branch.len(), 1);
        assert!(else_branch.is_some());
        assert_eq!(else_branch.as_ref().unwrap().len(), 1);
    } else {
        panic!("Expected If");
    }
}

#[test]
fn test_if_block() {
    let prog = parse("IF X > 0 THEN\nPRINT X\nEND IF").unwrap();
    if let StmtKind::If {
        then_branch,
        else_branch,
        ..
    } = &prog.statements[0].kind
    {
        assert_eq!(then_branch.len(), 1);
        assert!(else_branch.is_none());
    } else {
        panic!("Expected If");
    }
}

#[test]
fn test_if_block_with_else() {
    let prog = parse("IF X > 0 THEN\nPRINT X\nELSE\nPRINT Y\nEND IF").unwrap();
    if let StmtKind::If {
        then_branch,
        else_branch,
        ..
    } = &prog.statements[0].kind
    {
        assert_eq!(then_branch.len(), 1);
        assert!(else_branch.is_some());
    } else {
        panic!("Expected If");
    }
}

// For Tests

#[test]
fn test_for_simple() {
    let prog = parse("FOR I = 1 TO 10\nPRINT I\nNEXT I").unwrap();
    assert_eq!(prog.statements.len(), 1);
    if let StmtKind::For {
        var,
        start,
        end,
        step,
        body,
    } = &prog.statements[0].kind
    {
        assert_eq!(var, "I");
        assert!(matches!(start, Expr::Literal(Literal::Integer(1))));
        assert!(matches!(end, Expr::Literal(Literal::Integer(10))));
        assert!(step.is_none());
        assert_eq!(body.len(), 1);
    } else {
        panic!("Expected For");
    }
}

#[test]
fn test_for_with_step() {
    let prog = parse("FOR I = 0 TO 100 STEP 10\nNEXT").unwrap();
    if let StmtKind::For { step, .. } = &prog.statements[0].kind {
        assert!(step.is_some());
        assert!(matches!(
            step.as_ref().unwrap(),
            Expr::Literal(Literal::Integer(10))
        ));
    } else {
        panic!("Expected For");
    }
}

#[test]
fn test_for_negative_step() {
    let prog = parse("FOR I = 10 TO 1 STEP -1\nNEXT").unwrap();
    if let StmtKind::For { step, .. } = &prog.statements[0].kind {
        assert!(step.is_some());
    } else {
        panic!("Expected For");
    }
}

// While Tests

#[test]
fn test_while_simple() {
    let prog = parse("WHILE X < 10\nX = X + 1\nWEND").unwrap();
    assert_eq!(prog.statements.len(), 1);
    if let StmtKind::While { condition, body } = &prog.statements[0].kind {
        assert!(matches!(
            condition,
            Expr::Binary {
                op: BinaryOp::Lt,
                ..
            }
        ));
        assert_eq!(body.len(), 1);
    } else {
        panic!("Expected While");
    }
}

// DoLoop Tests

#[test]
fn test_do_loop_simple() {
    let prog = parse("DO\nX = X + 1\nLOOP").unwrap();
    assert_eq!(prog.statements.len(), 1);
    if let StmtKind::DoLoop {
        condition,
        cond_at_start,
        body,
        ..
    } = &prog.statements[0].kind
    {
        assert!(condition.is_none());
        assert!(!*cond_at_start);
        assert_eq!(body.len(), 1);
    } else {
        panic!("Expected DoLoop");
    }
}

#[test]
fn test_do_while() {
    let prog = parse("DO WHILE X < 10\nX = X + 1\nLOOP").unwrap();
    if let StmtKind::DoLoop {
        condition,
        cond_at_start,
        is_until,
        ..
    } = &prog.statements[0].kind
    {
        assert!(condition.is_some());
        assert!(*cond_at_start);
        assert!(!*is_until);
    } else {
        panic!("Expected DoLoop");
    }
}

#[test]
fn test_do_until() {
    let prog = parse("DO UNTIL X >= 10\nX = X + 1\nLOOP").unwrap();
    if let StmtKind::DoLoop {
        condition,
        cond_at_start,
        is_until,
        ..
    } = &prog.statements[0].kind
    {
        assert!(condition.is_some());
        assert!(*cond_at_start);
        assert!(*is_until);
    } else {
        panic!("Expected DoLoop");
    }
}

// SelectCase Tests

#[test]
fn test_select_case_simple() {
    let prog = parse("SELECT CASE X\nCASE 1\nPRINT 1\nEND SELECT").unwrap();
    assert_eq!(prog.statements.len(), 1);
    if let StmtKind::SelectCase { expr, cases } = &prog.statements[0].kind {
        assert!(matches!(expr, Expr::Variable(_)));
        assert_eq!(cases.len(), 1);
        assert!(cases[0].0.is_some()); // Has a value
        assert_eq!(cases[0].1.len(), 1); // One statement in body
    } else {
        panic!("Expected SelectCase");
    }
}

#[test]
fn test_select_case_multiple() {
    let prog = parse("SELECT CASE X\nCASE 1\nPRINT 1\nCASE 2\nPRINT 2\nEND SELECT").unwrap();
    if let StmtKind::SelectCase { cases, .. } = &prog.statements[0].kind {
        assert_eq!(cases.len(), 2);
    } else {
        panic!("Expected SelectCase");
    }
}

#[test]
fn test_select_case_with_else() {
    let prog = parse("SELECT CASE X\nCASE 1\nPRINT 1\nCASE ELSE\nPRINT 0\nEND SELECT").unwrap();
    if let StmtKind::SelectCase { cases, .. } = &prog.statements[0].kind {
        assert_eq!(cases.len(), 2);
        assert!(cases[0].0.is_some()); // CASE 1
        assert!(cases[1].0.is_none()); // CASE ELSE
    } else {
        panic!("Expected SelectCase");
    }
}

#[test]
fn test_select_case_string() {
    let prog = parse("SELECT CASE A$\nCASE \"yes\"\nPRINT 1\nEND SELECT").unwrap();
    if let StmtKind::SelectCase { expr, cases } = &prog.statements[0].kind {
        assert!(matches!(expr, Expr::Variable(_)));
        assert_eq!(cases.len(), 1);
        match cases[0].0.as_deref() {
            Some([CaseClause::Value(Expr::Literal(Literal::String(s)))]) => {
                assert_eq!(s, "yes")
            }
            other => panic!("Expected a single string CASE value, got {:?}", other),
        }
    } else {
        panic!("Expected SelectCase");
    }
}

// Goto Tests

#[test]
fn test_goto_line_number() {
    let prog = parse("GOTO 100").unwrap();
    assert_eq!(prog.statements.len(), 1);
    if let StmtKind::Goto(target) = &prog.statements[0].kind {
        assert!(matches!(target, GotoTarget::Line(100)));
    } else {
        panic!("Expected Goto");
    }
}

#[test]
fn test_goto_label() {
    let prog = parse("GOTO MYLOOP").unwrap();
    if let StmtKind::Goto(target) = &prog.statements[0].kind {
        if let GotoTarget::Label(name) = target {
            assert_eq!(name, "MYLOOP");
        } else {
            panic!("Expected label target");
        }
    } else {
        panic!("Expected Goto");
    }
}

// Gosub Tests

#[test]
fn test_gosub_line_number() {
    let prog = parse("GOSUB 1000").unwrap();
    assert_eq!(prog.statements.len(), 1);
    if let StmtKind::Gosub(target) = &prog.statements[0].kind {
        assert!(matches!(target, GotoTarget::Line(1000)));
    } else {
        panic!("Expected Gosub");
    }
}

#[test]
fn test_gosub_label() {
    let prog = parse("GOSUB MYSUB").unwrap();
    if let StmtKind::Gosub(target) = &prog.statements[0].kind {
        assert!(matches!(target, GotoTarget::Label(_)));
    } else {
        panic!("Expected Gosub");
    }
}

// Return Tests

#[test]
fn test_return() {
    let prog = parse("RETURN").unwrap();
    assert_eq!(prog.statements.len(), 1);
    assert!(matches!(&prog.statements[0].kind, StmtKind::Return(None)));
}

// OnGoto Tests

#[test]
fn test_on_goto() {
    let prog = parse("ON X GOTO 10, 20, 30").unwrap();
    assert_eq!(prog.statements.len(), 1);
    if let StmtKind::OnGoto { expr, targets } = &prog.statements[0].kind {
        assert!(matches!(expr, Expr::Variable(_)));
        assert_eq!(targets.len(), 3);
    } else {
        panic!("Expected OnGoto");
    }
}

// Dim Tests

#[test]
fn test_dim_single() {
    let prog = parse("DIM A(10)").unwrap();
    assert_eq!(prog.statements.len(), 1);
    if let StmtKind::Dim { decls, .. } = &prog.statements[0].kind {
        assert_eq!(decls.len(), 1);
        assert_eq!(decls[0].name, "A");
        assert_eq!(decls[0].dimensions.as_ref().unwrap().len(), 1);
    } else {
        panic!("Expected Dim");
    }
}

#[test]
fn test_dim_multiple() {
    let prog = parse("DIM A(10), B$(100), C(50)").unwrap();
    if let StmtKind::Dim { decls, .. } = &prog.statements[0].kind {
        assert_eq!(decls.len(), 3);
        assert_eq!(decls[0].name, "A");
        assert_eq!(decls[1].name, "B$");
        assert_eq!(decls[2].name, "C");
    } else {
        panic!("Expected Dim");
    }
}

#[test]
fn test_dim_2d() {
    let prog = parse("DIM A(10, 20)").unwrap();
    if let StmtKind::Dim { decls, .. } = &prog.statements[0].kind {
        assert_eq!(decls.len(), 1);
        assert_eq!(decls[0].name, "A");
        assert_eq!(decls[0].dimensions.as_ref().unwrap().len(), 2);
    } else {
        panic!("Expected Dim");
    }
}

#[test]
fn test_dim_3d() {
    let prog = parse("DIM Matrix(5, 10, 15)").unwrap();
    if let StmtKind::Dim { decls, .. } = &prog.statements[0].kind {
        assert_eq!(decls.len(), 1);
        assert_eq!(decls[0].name, "MATRIX");
        assert_eq!(decls[0].dimensions.as_ref().unwrap().len(), 3);
    } else {
        panic!("Expected Dim");
    }
}

#[test]
fn test_dim_mixed_declarators() {
    let prog = parse("DIM A(3), B AS INTEGER, C(2) AS LONG").unwrap();
    let StmtKind::Dim { decls, .. } = &prog.statements[0].kind else {
        panic!("Expected Dim");
    };
    assert_eq!(decls.len(), 3);
    assert_eq!(decls[0].name, "A");
    assert!(decls[0].ty.is_none());
    assert_eq!(decls[1].name, "B");
    assert!(decls[1].dimensions.is_none());
    assert!(decls[1].ty.is_some());
    assert_eq!(decls[2].dimensions.as_ref().unwrap().len(), 1);
    assert!(decls[2].ty.is_some());
}

#[test]
fn test_redim_with_as_type() {
    let prog = parse("REDIM PRESERVE A(5) AS INTEGER").unwrap();
    let StmtKind::Redim { decls, preserve } = &prog.statements[0].kind else {
        panic!("Expected Redim");
    };
    assert!(preserve);
    assert_eq!(decls.len(), 1);
    assert_eq!(decls[0].name, "A");
    assert!(decls[0].ty.is_some());
}

#[test]
fn test_array_access_2d() {
    let prog = parse("X = A(1, 2)").unwrap();
    if let StmtKind::Let { value, .. } = &prog.statements[0].kind {
        if let Expr::FnCall { name, args } = value {
            assert_eq!(name, "A");
            assert_eq!(args.len(), 2);
        } else {
            panic!("Expected FnCall (array access)");
        }
    } else {
        panic!("Expected Let");
    }
}

#[test]
fn test_array_assign_2d() {
    let prog = parse("A(1, 2) = 42").unwrap();
    if let StmtKind::Let { name, indices, .. } = &prog.statements[0].kind {
        assert_eq!(name, "A");
        assert!(indices.is_some());
        assert_eq!(indices.as_ref().unwrap().len(), 2);
    } else {
        panic!("Expected Let with indices");
    }
}

// Sub Tests

#[test]
fn test_sub_no_params() {
    let prog = parse("SUB MySub\nPRINT X\nEND SUB").unwrap();
    assert_eq!(prog.statements.len(), 1);
    if let StmtKind::Sub {
        name, params, body, ..
    } = &prog.statements[0].kind
    {
        assert_eq!(name, "MYSUB");
        assert!(params.is_empty());
        assert_eq!(body.len(), 1);
    } else {
        panic!("Expected Sub");
    }
}

#[test]
fn test_sub_with_params() {
    let prog = parse("SUB MySub(A, B, C)\nPRINT A + B + C\nEND SUB").unwrap();
    if let StmtKind::Sub { params, .. } = &prog.statements[0].kind {
        assert_eq!(params.len(), 3);
    } else {
        panic!("Expected Sub");
    }
}

// Function Tests

#[test]
fn test_function_no_params() {
    let prog = parse("FUNCTION GetValue\nGetValue = 42\nEND FUNCTION").unwrap();
    assert_eq!(prog.statements.len(), 1);
    if let StmtKind::Function {
        name, params, body, ..
    } = &prog.statements[0].kind
    {
        assert_eq!(name, "GETVALUE");
        assert!(params.is_empty());
        assert_eq!(body.len(), 1);
    } else {
        panic!("Expected Function");
    }
}

#[test]
fn test_function_with_params() {
    let prog = parse("FUNCTION Add(A, B)\nAdd = A + B\nEND FUNCTION").unwrap();
    if let StmtKind::Function { name, params, .. } = &prog.statements[0].kind {
        assert_eq!(name, "ADD");
        assert_eq!(params.len(), 2);
    } else {
        panic!("Expected Function");
    }
}

// Call Tests

#[test]
fn test_call_no_args() {
    let prog = parse("MySub").unwrap();
    assert_eq!(prog.statements.len(), 1);
    if let StmtKind::Call { name, args } = &prog.statements[0].kind {
        assert_eq!(name, "MYSUB");
        assert!(args.is_empty());
    } else {
        panic!("Expected Call");
    }
}

#[test]
fn test_call_with_parens() {
    let prog = parse("MySub(1, 2, 3)").unwrap();
    if let StmtKind::Call { name, args } = &prog.statements[0].kind {
        assert_eq!(name, "MYSUB");
        assert_eq!(args.len(), 3);
    } else {
        panic!("Expected Call");
    }
}

#[test]
fn test_call_without_parens() {
    let prog = parse("MySub 1, 2, 3").unwrap();
    if let StmtKind::Call { args, .. } = &prog.statements[0].kind {
        assert_eq!(args.len(), 3);
    } else {
        panic!("Expected Call");
    }
}

// Data Tests

#[test]
fn test_data_integers() {
    let prog = parse("DATA 1, 2, 3, 4, 5").unwrap();
    assert_eq!(prog.statements.len(), 1);
    if let StmtKind::Data(values) = &prog.statements[0].kind {
        assert_eq!(values.len(), 5);
        assert_eq!(values[0].text, "1");
        assert!(!values[0].quoted);
    } else {
        panic!("Expected Data");
    }
}

#[test]
fn test_data_mixed() {
    let prog = parse(r#"DATA 1, 3.14, "hello""#).unwrap();
    if let StmtKind::Data(values) = &prog.statements[0].kind {
        assert_eq!(values.len(), 3);
        assert_eq!(values[1].text, "3.14");
        assert_eq!(values[2].text, "hello");
        assert!(values[2].quoted);
    } else {
        panic!("Expected Data");
    }
}

#[test]
fn test_data_negative() {
    let prog = parse("DATA -5, -3.14").unwrap();
    if let StmtKind::Data(values) = &prog.statements[0].kind {
        assert_eq!(values[0].text, "-5");
    } else {
        panic!("Expected Data");
    }
}

// Read Tests

#[test]
fn test_read_single() {
    let prog = parse("READ X").unwrap();
    assert_eq!(prog.statements.len(), 1);
    if let StmtKind::Read(vars) = &prog.statements[0].kind {
        assert_eq!(vars.len(), 1);
        assert_eq!(vars[0].name, "X");
    } else {
        panic!("Expected Read");
    }
}

#[test]
fn test_read_multiple() {
    let prog = parse("READ A, B, C$").unwrap();
    if let StmtKind::Read(vars) = &prog.statements[0].kind {
        assert_eq!(vars.len(), 3);
    } else {
        panic!("Expected Read");
    }
}

// Restore Tests

#[test]
fn test_restore_simple() {
    let prog = parse("RESTORE").unwrap();
    assert_eq!(prog.statements.len(), 1);
    if let StmtKind::Restore(target) = &prog.statements[0].kind {
        assert!(target.is_none());
    } else {
        panic!("Expected Restore");
    }
}

#[test]
fn test_restore_with_target() {
    let prog = parse("RESTORE 100").unwrap();
    if let StmtKind::Restore(target) = &prog.statements[0].kind {
        assert!(target.is_some());
    } else {
        panic!("Expected Restore");
    }
}

// Cls Tests

#[test]
fn test_cls() {
    let prog = parse("CLS").unwrap();
    assert_eq!(prog.statements.len(), 1);
    assert!(matches!(&prog.statements[0].kind, StmtKind::Cls(None)));
}

// End Tests

#[test]
fn test_end() {
    let prog = parse("END").unwrap();
    assert_eq!(prog.statements.len(), 1);
    assert!(matches!(&prog.statements[0].kind, StmtKind::End));
}

// Stop Tests

#[test]
fn test_stop() {
    let prog = parse("STOP").unwrap();
    assert_eq!(prog.statements.len(), 1);
    assert!(matches!(&prog.statements[0].kind, StmtKind::Stop));
}

// Expression Tests

#[test]
fn test_expr_precedence() {
    // 2 + 3 * 4 should be 2 + (3 * 4) = 14, not (2 + 3) * 4 = 20
    let prog = parse("X = 2 + 3 * 4").unwrap();
    if let StmtKind::Let { value, .. } = &prog.statements[0].kind {
        if let Expr::Binary { op, right, .. } = value {
            assert_eq!(*op, BinaryOp::Add);
            assert!(matches!(
                right.as_ref(),
                Expr::Binary {
                    op: BinaryOp::Mul,
                    ..
                }
            ));
        } else {
            panic!("Expected binary expression");
        }
    } else {
        panic!("Expected Let");
    }
}

#[test]
fn test_expr_power_left_associative() {
    // 2 ^ 3 ^ 2 is (2 ^ 3) ^ 2 = 64, as GW-BASIC and QuickBASIC evaluate
    // it. This asserted the opposite nesting until associativity was made
    // uniform: every operator here associates left to right.
    let prog = parse("X = 2 ^ 3 ^ 2").unwrap();
    if let StmtKind::Let { value, .. } = &prog.statements[0].kind {
        if let Expr::Binary { op, left, .. } = value {
            assert_eq!(*op, BinaryOp::Pow);
            assert!(matches!(
                left.as_ref(),
                Expr::Binary {
                    op: BinaryOp::Pow,
                    ..
                }
            ));
        } else {
            panic!("Expected binary expression");
        }
    } else {
        panic!("Expected Let");
    }
}

#[test]
fn test_expr_parentheses() {
    let prog = parse("X = (2 + 3) * 4").unwrap();
    if let StmtKind::Let { value, .. } = &prog.statements[0].kind {
        if let Expr::Binary { op, left, .. } = value {
            assert_eq!(*op, BinaryOp::Mul);
            assert!(matches!(
                left.as_ref(),
                Expr::Binary {
                    op: BinaryOp::Add,
                    ..
                }
            ));
        } else {
            panic!("Expected binary expression");
        }
    } else {
        panic!("Expected Let");
    }
}

#[test]
fn test_expr_unary_neg() {
    let prog = parse("X = -5").unwrap();
    if let StmtKind::Let { value, .. } = &prog.statements[0].kind {
        assert!(matches!(
            value,
            Expr::Unary {
                op: UnaryOp::Neg,
                ..
            }
        ));
    } else {
        panic!("Expected Let");
    }
}

#[test]
fn test_expr_unary_not() {
    let prog = parse("X = NOT Y").unwrap();
    if let StmtKind::Let { value, .. } = &prog.statements[0].kind {
        assert!(matches!(
            value,
            Expr::Unary {
                op: UnaryOp::Not,
                ..
            }
        ));
    } else {
        panic!("Expected Let");
    }
}

#[test]
fn test_expr_logical_operators() {
    // OR and XOR share the lowest level and associate left to right, and
    // AND binds tighter than both, so this groups as
    // ((A AND B) OR C) XOR D and the outermost operator is XOR.
    //
    // This asserted OR at the top, which held only because XOR used to have
    // a level of its own that bound tighter than AND -- contradicting
    // LANGREF's table, which puts OR and XOR together.
    let prog = parse("X = A AND B OR C XOR D").unwrap();
    let StmtKind::Let { value, .. } = &prog.statements[0].kind else {
        panic!("Expected Let");
    };
    let Expr::Binary {
        op: BinaryOp::Xor,
        left,
        ..
    } = value
    else {
        panic!("Expected XOR at the top, got {:?}", value);
    };
    let Expr::Binary {
        op: BinaryOp::Or,
        left: or_left,
        ..
    } = left.as_ref()
    else {
        panic!("Expected OR beneath the XOR, got {:?}", left);
    };
    assert!(
        matches!(
            or_left.as_ref(),
            Expr::Binary {
                op: BinaryOp::And,
                ..
            }
        ),
        "AND binds tighter than both"
    );
}

#[test]
fn test_expr_comparison() {
    let prog = parse("X = A < B").unwrap();
    if let StmtKind::Let { value, .. } = &prog.statements[0].kind {
        assert!(matches!(
            value,
            Expr::Binary {
                op: BinaryOp::Lt,
                ..
            }
        ));
    } else {
        panic!("Expected Let");
    }
}

#[test]
fn test_expr_all_comparison_ops() {
    for (input, expected_op) in [
        ("X = A = B", BinaryOp::Eq),
        ("X = A <> B", BinaryOp::Ne),
        ("X = A < B", BinaryOp::Lt),
        ("X = A > B", BinaryOp::Gt),
        ("X = A <= B", BinaryOp::Le),
        ("X = A >= B", BinaryOp::Ge),
    ] {
        let prog = parse(input).unwrap();
        if let StmtKind::Let { value, .. } = &prog.statements[0].kind {
            if let Expr::Binary { op, .. } = value {
                assert_eq!(*op, expected_op, "Failed for input: {}", input);
            } else {
                panic!("Expected binary for: {}", input);
            }
        } else {
            panic!("Expected Let for: {}", input);
        }
    }
}

#[test]
fn test_expr_all_arithmetic_ops() {
    for (input, expected_op) in [
        ("X = A + B", BinaryOp::Add),
        ("X = A - B", BinaryOp::Sub),
        ("X = A * B", BinaryOp::Mul),
        ("X = A / B", BinaryOp::Div),
        ("X = A \\ B", BinaryOp::IntDiv),
        ("X = A MOD B", BinaryOp::Mod),
        ("X = A ^ B", BinaryOp::Pow),
    ] {
        let prog = parse(input).unwrap();
        if let StmtKind::Let { value, .. } = &prog.statements[0].kind {
            if let Expr::Binary { op, .. } = value {
                assert_eq!(*op, expected_op, "Failed for input: {}", input);
            } else {
                panic!("Expected binary for: {}", input);
            }
        } else {
            panic!("Expected Let for: {}", input);
        }
    }
}

#[test]
fn test_expr_function_call() {
    let prog = parse("X = SIN(3.14)").unwrap();
    if let StmtKind::Let { value, .. } = &prog.statements[0].kind {
        if let Expr::FnCall { name, args } = value {
            assert_eq!(name, "SIN");
            assert_eq!(args.len(), 1);
        } else {
            panic!("Expected FnCall");
        }
    } else {
        panic!("Expected Let");
    }
}

#[test]
fn test_expr_function_multiple_args() {
    let prog = parse("X = MID$(A$, 1, 5)").unwrap();
    if let StmtKind::Let { value, .. } = &prog.statements[0].kind {
        if let Expr::FnCall { name, args } = value {
            assert_eq!(name, "MID$");
            assert_eq!(args.len(), 3);
        } else {
            panic!("Expected FnCall");
        }
    } else {
        panic!("Expected Let");
    }
}

// Integration Tests

#[test]
fn test_colon_separator() {
    let prog = parse("X = 1 : Y = 2 : PRINT X").unwrap();
    assert_eq!(prog.statements.len(), 3);
}

#[test]
fn test_complex_program() {
    let prog = parse(
        r#"
        10 CLS
        20 PRINT "Enter a number:"
        30 INPUT N
        40 FOR I = 1 TO N
        50 PRINT I; " squared is "; I * I
        60 NEXT I
        70 END
    "#,
    )
    .unwrap();
    // Should have 7 labels + 7 statements = 14
    assert!(prog.statements.len() >= 7);
}
