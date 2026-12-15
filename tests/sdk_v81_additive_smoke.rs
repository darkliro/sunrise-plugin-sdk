use sunrise_plugin_sdk::advancement::AdvancementEngine;
use sunrise_plugin_sdk::enchantment::EnchantmentEngine;
use sunrise_plugin_sdk::loot::LootEngine;
use sunrise_plugin_sdk::plugin::{ApiVersion, CURRENT_API_VERSION};
use sunrise_plugin_sdk::server::ServerContext;
use sunrise_plugin_sdk::live_host::LiveServerHost;

#[test]
fn sdk_v81_additive_hosts_default_none_and_keep_v80_api_compat() {
    assert_eq!(CURRENT_API_VERSION, ApiVersion::new(8, 0));
    let mut host = LiveServerHost::new();
    assert!(host.advancement_host().is_none());
    assert!(host.loot_host().is_none());
    assert!(host.enchantment_host().is_none());
    let _adv = AdvancementEngine::new();
    let _loot = LootEngine::new();
    let _ench = EnchantmentEngine::new();
}
