//! Slash-command grammar fixtures and generated invocations.

use crate::message::domain::{SlashCommandError, SlashCommandInvocation};
use proptest::prelude::*;
use rstest::rstest;

/// Compare the two parsers on exactly the same input without executing it.
#[rstest]
#[case::equals("/c k=a=b", "a=b", vec!["/c", "k=a=b"])]
#[case::empty("/c k=''", "", vec!["/c", "k="])]
#[case::single(r"/c k='\x'", "x", vec!["/c", r"k=\x"])]
#[case::double(r#"/c k="\x""#, "x", vec!["/c", r"k=\x"])]
#[case::separator("/c\u{2003}k=x", "x", vec!["/c\u{2003}k=x"])]
#[case::fragments("/c k=a'b c'd", "ab cd", vec!["/c", "k=ab cd"])]
fn tokenization_contract(
    #[case] raw: &str,
    #[case] expected: &str,
    #[case] shell_words: Vec<&str>,
) {
    let invocation = SlashCommandInvocation::parse(raw).expect("valid command");
    assert_eq!(
        invocation.parameters().get("k").map(String::as_str),
        Some(expected),
        "decoded value for {raw:?}"
    );
    let words = shlex::split(raw).expect("shlex accepts this fixture");
    assert_eq!(words, shell_words, "comparison tokenizer for {raw:?}");
}

/// An escaped matching quote remains data in either delimiter style.
#[rstest]
#[case(r"/c k='a\'b'", "a'b")]
#[case(r#"/c k="a\"b""#, "a\"b")]
fn escaped_quote_does_not_close_value(#[case] raw: &str, #[case] expected: &str) {
    let invocation = SlashCommandInvocation::parse(raw).expect("matching quote escaped");
    assert_eq!(
        invocation.parameters().get("k").map(String::as_str),
        Some(expected),
        "escaped quote must survive for {raw:?}"
    );
}

/// The shell tokenizer consumes the backslash that Corbusier must diagnose.
#[test]
fn rejects_bare_escape_before_reading_the_next_character() {
    let raw = r"/c k=\x";
    assert_eq!(
        shlex::split(raw).expect("shell escape"),
        ["/c", "k=x"],
        "negative control must accept a bare escape"
    );
    assert_eq!(
        SlashCommandInvocation::parse(raw),
        Err(SlashCommandError::InvalidParameterToken {
            token: r"k=\".into()
        }),
        "diagnose the token through its first bare backslash"
    );
}

/// Scanner failures precede semantic checks, which follow source order.
#[rstest]
#[case("bad k='", SlashCommandError::UnterminatedQuotedValue)]
#[case("/c k='x\\", SlashCommandError::UnterminatedQuotedValue)]
#[case("/c A=1 a=2 bad", SlashCommandError::DuplicateParameter("a".into()))]
#[case("/c bad A=1 a=2", SlashCommandError::InvalidParameterToken { token: "bad".into() })]
#[case("/é", SlashCommandError::InvalidCommandName("é".into()))]
fn diagnostic_precedence(#[case] raw: &str, #[case] error: SlashCommandError) {
    assert_eq!(
        SlashCommandInvocation::parse(raw),
        Err(error),
        "input {raw:?}"
    );
}

proptest! {
    #[test]
    fn generated_command_and_malformed_edits(
        fields in prop::collection::btree_map("[a-z][a-z0-9_-]{0,5}", ".{0,16}", 1..6),
        quote in prop_oneof![Just('\''), Just('"')],
        separator in prop_oneof![Just(' '), Just('\u{2003}'), Just('\t')],
    ) {
        // Render a semantic tree. Escaping every scalar is legal in either quote style.
        let mut input = String::from("/TeSt");
        for (key, value) in fields.iter().rev() {
            input.push(separator);
            input.push_str(&key.to_ascii_uppercase());
            input.push('=');
            input.push(quote);
            for scalar in value.chars() {
                input.push('\\');
                input.push(scalar);
            }
            input.push(quote);
        }
        let parsed = SlashCommandInvocation::parse(&input)?;
        prop_assert_eq!(parsed.command(), "test");
        prop_assert_eq!(parsed.parameters(), &fields);
        let (key, _) = fields.first_key_value().ok_or("missing generated key")
            .map_err(TestCaseError::fail)?;
        let collision = format!("{input} {key}=again");
        prop_assert_eq!(
            SlashCommandInvocation::parse(&collision),
            Err(SlashCommandError::DuplicateParameter(key.clone()))
        );
        let _ = input.pop();
        prop_assert_eq!(
            SlashCommandInvocation::parse(&input),
            Err(SlashCommandError::UnterminatedQuotedValue)
        );
        input.push('\\');
        prop_assert_eq!(
            SlashCommandInvocation::parse(&input),
            Err(SlashCommandError::UnterminatedQuotedValue)
        );
    }
}
