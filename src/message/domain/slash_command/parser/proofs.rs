//! Bounded checks of the production scanner, without a second tokenizer.

use super::{SlashCommandError, TokenizeState, process_quoted_character, tokenize};

/// An escape consumes exactly one ASCII scalar and cannot close either quote.
#[kani::proof]
#[kani::unwind(12)]
fn escaped_ascii_stays_in_quote() {
    let byte: u8 = kani::any();
    kani::assume(byte.is_ascii());
    let quote = if kani::any() { '"' } else { '\'' };
    let mut state = TokenizeState::new();
    state.in_quotes = Some(quote);
    process_quoted_character('\\', quote, &mut state);
    assert!(state.escaped, "backslash begins an escape");
    process_quoted_character(char::from(byte), quote, &mut state);
    assert_eq!(state.in_quotes, Some(quote), "escape keeps the quote open");
    assert!(!state.escaped, "escape consumed");
    assert_eq!(state.current.as_bytes(), &[byte], "one literal byte");
}

/// A bounded scan terminates, and an opening quote followed by a plain
/// character and a dangling escape must fail at end of input.
#[kani::proof]
#[kani::unwind(16)]
fn three_byte_scan_finishes() {
    let bytes: [u8; 3] = kani::any();
    let Ok(input) = std::str::from_utf8(&bytes) else {
        return;
    };
    let result = tokenize(input);
    let [first, second, last] = bytes;
    if matches!(first, b'\'' | b'"') && second != first && last == b'\\' {
        assert_eq!(
            result,
            Err(SlashCommandError::UnterminatedQuotedValue),
            "unfinished quote must be rejected"
        );
    }
}
