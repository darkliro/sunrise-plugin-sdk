#![deny(clippy::unwrap_used, clippy::expect_used)]

use sunrise_plugin_sdk::prelude::*;

pub fn plugin_meta() -> PluginMeta {
    PluginMeta::new("new-sunrise-plugin", env!("CARGO_PKG_VERSION"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn meta_matches_package_name() {
        let meta = plugin_meta();
        assert_eq!(meta.name, "new-sunrise-plugin");
        assert_eq!(meta.version, env!("CARGO_PKG_VERSION"));
    }
}
