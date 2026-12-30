//! Check port validation at the executable boundary without starting a server.

use rstest::rstest;
use std::process::Command;

#[rstest]
#[case::absent(None, "DATABASE_URL")]
#[case::zero(Some("0"), "DATABASE_URL")]
#[case::upper_bound(Some("65535"), "DATABASE_URL")]
#[case::blank(Some(""), "CORBUSIER_PORT")]
#[case::overflow(Some("65536"), "CORBUSIER_PORT")]
#[case::malformed(Some("invalid-port"), "CORBUSIER_PORT")]
fn startup_reports_first_invalid_setting(
    #[case] port: Option<&str>,
    #[case] expected: &str,
) -> std::io::Result<()> {
    // An absent database setting stops valid port cases before network I/O.
    let mut server = Command::new(env!("CARGO_BIN_EXE_corbusier"));
    server.env_clear();
    if let Some(value) = port {
        server.env("CORBUSIER_PORT", value);
    }
    let output = server.output()?;
    let diagnostic = String::from_utf8_lossy(&output.stderr);
    assert!(
        !output.status.success(),
        "startup must reject incomplete configuration"
    );
    assert!(
        diagnostic.contains(expected),
        "expected the first invalid setting to be {expected}, got {diagnostic}"
    );
    assert!(
        !diagnostic.contains("invalid-port"),
        "do not echo rejected settings"
    );
    Ok(())
}
