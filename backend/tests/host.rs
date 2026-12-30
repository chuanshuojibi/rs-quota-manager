use gateway_plugin_sdk::{Manifest, PROTOCOL_VERSION};

const SOURCE: &[u8] = include_bytes!("../../plugin.json");

#[test]
fn host_versions() {
    assert_eq!(PROTOCOL_VERSION, 9);
    let source = Manifest::from_author_slice(SOURCE).unwrap();
    assert_eq!(source.version.to_string(), env!("CARGO_PKG_VERSION"));
    for (version, accepted) in [
        ("3.69.0", false),
        ("3.70.0-rc.3", false),
        ("3.70.0-rc.4", true),
        ("3.70.0", true),
        ("3.70.1-rc.1", true),
        ("3.70.1-rc.2", true),
        ("3.70.1-rc.3", true),
        ("3.70.1", false),
        ("3.71.0", false),
    ] {
        assert_eq!(
            source.engines.codex_proxy_rs.matches(&version.parse().unwrap()),
            accepted,
            "{version}"
        );
    }
}
