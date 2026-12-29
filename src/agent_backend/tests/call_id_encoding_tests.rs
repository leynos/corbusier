//! Compatibility checks for persisted call IDs and their byte encoding.

use crate::agent_backend::domain::{ToolCallRequest, deterministic_tool_call_id};
use proptest::{
    prelude::{Just, any, prop},
    prop_assert_eq, prop_oneof, proptest,
};
use rstest::rstest;
use serde_json::json;
use sha2::{Digest, Sha256};
use std::fmt::Write as _;

/// Independent formatting oracle for arbitrary byte prefixes.
fn formatted_prefix(bytes: &[u8], limit: usize) -> Result<String, std::fmt::Error> {
    let mut expected = String::new();
    for byte in bytes.iter().take(limit) {
        write!(expected, "{byte:02x}")?;
    }
    Ok(expected)
}

/// Preserve the previous encoder's leading-zero, nibble and truncation vectors.
#[rstest]
#[case::empty(&[], 0, "")]
#[case::leading_zeroes(&[0x00, 0x0f, 0xff, 0xa0], usize::MAX, "000fffa0")]
#[case::all_nibbles(&[0x01, 0x23, 0x45, 0x67, 0x89, 0xab, 0xcd, 0xef], 8, "0123456789abcdef")]
#[case::truncates(&[0x0f, 0xff, 0x10], 2, "0fff")]
#[case::zero_limit(&[0x0f], 0, "")]
#[case::limit_beyond_input(&[0x0f], 8, "0f")]
fn renders_byte_prefix(#[case] bytes: &[u8], #[case] limit: usize, #[case] expected: &str) {
    let prefix = bytes.get(..limit).unwrap_or(bytes);
    assert_eq!(hex::encode(prefix), expected, "prefix limit {limit} bytes");
}

/// Cover every single-byte representation, including leading zeroes.
#[test]
fn every_byte_has_two_lowercase_digits() {
    for byte in u8::MIN..=u8::MAX {
        assert_eq!(hex::encode([byte]), format!("{byte:02x}"), "byte {byte}");
    }
}

/// Preserve the SHA-256 abc vector at both original widths.
#[test]
fn digest_encoding_matches_published_vector() {
    let digest = Sha256::digest(b"abc");
    assert_eq!(
        hex::encode(digest),
        "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad",
        "full SHA-256 digest"
    );
    let (prefix, _) = digest.split_ref::<sha2::digest::consts::U4>();
    assert_eq!(hex::encode(prefix), "ba7816bf", "four-byte prefix");
}

proptest! {
    #[test]
    fn arbitrary_prefixes_match_formatting(
        bytes in prop::collection::vec(any::<u8>(), 0..=256),
        limit in prop_oneof![0..=256usize, Just(usize::MAX)],
    ) {
        let prefix = bytes.get(..limit).unwrap_or(&bytes);
        prop_assert_eq!(hex::encode(prefix), formatted_prefix(&bytes, limit)?);
    }

    #[test]
    fn persisted_turn_id_matches_canonical_payload(
        query in "[a-z0-9]{0,40}",
        index in 0..1000usize,
    ) {
        let request = ToolCallRequest::new("search", json!({"query": query}))?;
        let payload = format!(
            r#"{{"index":{index},"parameters":{{"query":"{query}"}},"tool_name":"search"}}"#
        );
        let digest = Sha256::digest(payload.as_bytes());
        let expected = format!("call-{}", formatted_prefix(&digest, digest.len())?);
        prop_assert_eq!(deterministic_tool_call_id(&request, index), expected);
    }
}
