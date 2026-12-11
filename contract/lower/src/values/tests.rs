use super::*;
use std::cell::Cell;

thread_local! {
    static STRING_ARM_VISITS: Cell<Option<usize>> = const { Cell::new(None) };
}

pub(super) fn record_string_arm_visit() {
    STRING_ARM_VISITS.with(|visits| {
        if let Some(count) = visits.get() {
            assert!(count < 1_000, "shared initializer exceeded 1,000 visits");
            visits.set(Some(count + 1));
        }
    });
}

#[test]
fn shared_numeric_lets_are_checked_once_per_binding() {
    let span = Span::point(1, 1);
    let mut expr = Expr::Ident("a29".into(), span);
    for depth in (0..30).rev() {
        let value = if depth == 0 {
            Expr::Number(0.5, span)
        } else {
            let name = format!("a{}", depth - 1);
            Expr::Ternary(
                Box::new(Expr::Bool(true, span)),
                Box::new(Expr::Ident(name.clone(), span)),
                Box::new(Expr::Ident(name, span)),
                span,
            )
        };
        expr = Expr::Let {
            name: format!("a{depth}"),
            value: Box::new(value),
            body: Box::new(expr),
            span,
        };
    }
    struct ResetVisits;
    impl Drop for ResetVisits {
        fn drop(&mut self) {
            STRING_ARM_VISITS.with(|visits| visits.set(None));
        }
    }
    let _reset = ResetVisits;
    STRING_ARM_VISITS.with(|visits| visits.set(Some(0)));
    assert_eq!(
        computed_string_arm(
            &expr,
            &Scope::default(),
            &Shapes::default(),
            &[StyleId::Opacity],
            &[]
        ),
        None
    );
    let visits = STRING_ARM_VISITS.with(Cell::get).unwrap();
    assert!(visits < 128, "shared initializer expanded {visits} times");
}

#[test]
fn expanded_let_checks_only_the_branch_its_body_uses() {
    let span = Span::point(1, 1);
    let string_span = Span::point(1, 12);
    let choice = Expr::Ternary(
        Box::new(Expr::Bool(true, span)),
        Box::new(Expr::Number(0.5, span)),
        Box::new(Expr::Ident("label".into(), string_span)),
        span,
    );
    let mut scope = Scope::default();
    scope.push(vec![("label".into(), Ref::Local(0), Ty::String)]);
    let expr = Expr::Let {
        name: "choice".into(),
        value: Box::new(choice.clone()),
        body: Box::new(Expr::Ident("choice".into(), span)),
        span,
    };
    assert_eq!(
        computed_string_arm(&expr, &scope, &Shapes::default(), &[StyleId::Opacity], &[]),
        Some(string_span)
    );
    let unused = Expr::Let {
        name: "choice".into(),
        value: Box::new(choice),
        body: Box::new(Expr::Number(0.5, span)),
        span,
    };
    assert_eq!(
        computed_string_arm(
            &unused,
            &scope,
            &Shapes::default(),
            &[StyleId::Opacity],
            &[]
        ),
        None
    );
}

#[test]
fn mixed_types_inside_computed_arms_and_match_subjects_are_found() {
    let span = Span::point(1, 1);
    let mixed_span = Span::point(1, 12);
    let mut scope = Scope::default();
    scope.push(vec![("label".into(), Ref::Local(0), Ty::String)]);
    let mixed = Expr::Ternary(
        Box::new(Expr::Bool(true, span)),
        Box::new(Expr::Ident("label".into(), span)),
        Box::new(Expr::Number(1.0, span)),
        mixed_span,
    );
    let nested = Expr::Ternary(
        Box::new(Expr::Bool(true, span)),
        Box::new(Expr::Number(0.5, span)),
        Box::new(Expr::Call("toString".into(), vec![mixed.clone()], span)),
        span,
    );
    assert_eq!(
        computed_string_arm(
            &nested,
            &scope,
            &Shapes::default(),
            &[StyleId::Opacity],
            &[]
        ),
        Some(mixed_span)
    );
    let subject = Expr::Ternary(
        Box::new(Expr::Bool(true, span)),
        Box::new(Expr::Some(
            Box::new(Expr::Ident("label".into(), span)),
            span,
        )),
        Box::new(Expr::Some(Box::new(Expr::Number(1.0, span)), span)),
        mixed_span,
    );
    let matched = Expr::Match {
        subject: Box::new(subject),
        var: "x".into(),
        some: Box::new(Expr::Ident("x".into(), span)),
        none: Box::new(Expr::Number(0.0, span)),
        span,
    };
    assert_eq!(
        computed_string_arm(
            &matched,
            &scope,
            &Shapes::default(),
            &[StyleId::Opacity],
            &[]
        ),
        Some(mixed_span)
    );
}

#[test]
fn pressed_translation_checks_bound_literal_arms() {
    let span = Span::point(1, 1);
    for value in [
        Expr::Str("0 0 8px".into(), span),
        Expr::Ternary(
            Box::new(Expr::Bool(false, span)),
            Box::new(Expr::Str("4px 4px".into(), span)),
            Box::new(Expr::Str("0 0 8px".into(), span)),
            span,
        ),
    ] {
        let body = Expr::Ternary(
            Box::new(Expr::Bool(true, span)),
            Box::new(Expr::Str("4px 4px".into(), span)),
            Box::new(Expr::Ident("offset".into(), span)),
            span,
        );
        let attr = Attr {
            name: ":active translate".into(),
            value: Expr::Let {
                name: "offset".into(),
                value: Box::new(value),
                body: Box::new(body),
                span,
            },
            span,
            written: true,
        };
        let error = check_style_value(
            &attr,
            &[StyleId::PressTranslate],
            &Ty::String,
            &[],
            &Scope::default(),
            &Shapes::default(),
        )
        .unwrap_err();
        assert!(error.message.contains("a press is a 2D offset"), "{error}");
    }
}

#[test]
fn popover_checks_let_ascription_some_and_enum_types() {
    let attr_span = Span::point(1, 1);
    let expr_span = Span::point(7, 12);
    let check =
        |value: &Expr, ty: &Ty| check_prop_value("popover", value, attr_span, PropId::Popover, ty);

    // Direct literal uses the leaf's own span (caller span when substituted via prop).
    let literal_err = check(&Expr::Str("bogus".into(), expr_span), &Ty::String).unwrap_err();
    assert_eq!(
        (literal_err.id, literal_err.span),
        ("lower-attr-value", expr_span)
    );

    // Read `let` initializer is refused; unread initializer is ignored.
    let read_let = Expr::Let {
        name: "k".into(),
        value: Box::new(Expr::Str("bogus".into(), expr_span)),
        body: Box::new(Expr::Ident("k".into(), expr_span)),
        span: expr_span,
    };
    let read_err = check(&read_let, &Ty::String).unwrap_err();
    assert_eq!(
        (read_err.id, read_err.span),
        ("lower-attr-value", expr_span)
    );

    let unread_let = Expr::Let {
        name: "k".into(),
        value: Box::new(Expr::Str("bogus".into(), expr_span)),
        body: Box::new(Expr::Str("hint".into(), expr_span)),
        span: expr_span,
    };
    assert!(check(&unread_let, &Ty::String).is_ok());

    // Ascription's value and `some(…)` payload leaves are checked.
    let typed = Expr::Typed(
        Box::new(Expr::Str("bogus".into(), expr_span)),
        contract_syntax::TypeExpr::Named("string".into(), expr_span),
        expr_span,
    );
    assert_eq!(
        check(&typed, &Ty::String).unwrap_err().id,
        "lower-attr-value"
    );

    let some_let = Expr::Some(Box::new(read_let), expr_span);
    assert_eq!(
        check(&some_let, &Ty::Option(Box::new(Ty::String)))
            .unwrap_err()
            .id,
        "lower-attr-value"
    );

    // Enum and option<enum> types check every declared member at the value's span.
    let bad_enum = Ty::Enum(contract_types::EnumTy::unnamed(vec![
        "auto".into(),
        "tip".into(),
    ]));
    let ident = Expr::Ident("k".into(), expr_span);
    let enum_err = check(&ident, &bad_enum).unwrap_err();
    assert_eq!(
        (enum_err.id, enum_err.span),
        ("lower-attr-value", expr_span)
    );
    let opt_enum_err = check(&ident, &Ty::Option(Box::new(bad_enum))).unwrap_err();
    assert_eq!(
        (opt_enum_err.id, opt_enum_err.span),
        ("lower-attr-value", expr_span)
    );

    let ok_enum = Ty::Enum(contract_types::EnumTy::unnamed(vec![
        "".into(),
        "auto".into(),
        "hint".into(),
        "manual".into(),
    ]));
    assert!(check(&ident, &ok_enum).is_ok());
    assert!(check(&ident, &Ty::Option(Box::new(ok_enum))).is_ok());
}

#[test]
fn html_translate_takes_yes_or_no() {
    let span = Span::point(1, 1);
    let check = |value: &str| {
        check_prop_value(
            "htmlTranslate",
            &Expr::Str(value.into(), span),
            span,
            PropId::HtmlTranslate,
            &Ty::String,
        )
    };
    assert!(check("yes").is_ok());
    assert!(check("no").is_ok());
    assert_eq!(check("false").unwrap_err().id, "lower-attr-value");
}
