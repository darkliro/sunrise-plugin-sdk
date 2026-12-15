//! Owner-bound advancement capability.

use std::collections::{BTreeMap, BTreeSet};

use crate::capabilities::HostTeardownToken;
use crate::error::{ScheduleError, SdkError, SdkResult};
use crate::identity::PlayerId;
use crate::pdc::NamespacedKey;
use crate::plugin::owner_generation_ceiling;
use crate::progression::AdvancementProgress;

pub use crate::capabilities::AdvancementOwner;

/// Default cap on advancements registered or awarded by one plugin.
pub const DEFAULT_PLUGIN_QUOTA: usize = 1024;
/// Default cap on advancements registered or awarded across every plugin.
pub const DEFAULT_GLOBAL_QUOTA: usize = 8192;
/// Maximum criteria accepted in one custom advancement definition.
pub const MAX_CRITERIA_PER_ADVANCEMENT: usize = 64;

#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct AdvancementHandle(pub u64);

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AdvancementRequest {
    pub player: PlayerId,
    pub advancement: NamespacedKey,
    pub criterion: Option<String>,
}

impl AdvancementRequest {
    pub fn new(player: PlayerId, advancement: NamespacedKey) -> Self {
        Self {
            player,
            advancement,
            criterion: None,
        }
    }

    pub fn with_criterion(mut self, criterion: impl Into<String>) -> Self {
        self.criterion = Some(criterion.into());
        self
    }
}

/// Custom advancement registered by a plugin and its declared criteria.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CustomAdvancement {
    pub key: NamespacedKey,
    pub plugin: String,
    pub criteria: BTreeSet<String>,
}

/// Host-owned advancement awarding, progress, and teardown surface.
pub trait AdvancementHost {
    fn award_advancement(
        &mut self,
        owner: &AdvancementOwner,
        request: AdvancementRequest,
    ) -> SdkResult<AdvancementHandle>;

    fn revoke_advancement(
        &mut self,
        owner: &AdvancementOwner,
        handle: AdvancementHandle,
    ) -> SdkResult<bool>;

    fn advancement_progress(
        &self,
        owner: &AdvancementOwner,
        player: PlayerId,
        advancement: &NamespacedKey,
    ) -> Option<AdvancementProgress>;

    fn advancement_count(&self, owner: &AdvancementOwner) -> usize;

    fn register_advancement(
        &mut self,
        _owner: &AdvancementOwner,
        _advancement: NamespacedKey,
        _criteria: &[&str],
    ) -> SdkResult<()> {
        Err(SdkError::Unsupported(
            "advancement registration is not supported by this host".to_owned(),
        ))
    }

    fn grant_criterion(
        &mut self,
        _owner: &AdvancementOwner,
        _player: PlayerId,
        _advancement: &NamespacedKey,
        _criterion: &str,
    ) -> SdkResult<bool> {
        Err(SdkError::Unsupported(
            "advancement criteria are not supported by this host".to_owned(),
        ))
    }

    fn revoke_criterion(
        &mut self,
        _owner: &AdvancementOwner,
        _player: PlayerId,
        _advancement: &NamespacedKey,
        _criterion: &str,
    ) -> SdkResult<bool> {
        Err(SdkError::Unsupported(
            "advancement criteria are not supported by this host".to_owned(),
        ))
    }

    fn cleanup_plugin(&mut self, _token: &HostTeardownToken, plugin: &str) -> usize;
}

struct AdvancementRecord {
    plugin: String,
    request: AdvancementRequest,
}

struct PlayerProgress {
    plugin: String,
    player: PlayerId,
    key: NamespacedKey,
    progress: AdvancementProgress,
}

pub struct AdvancementEngine {
    records: BTreeMap<AdvancementHandle, AdvancementRecord>,
    registered: BTreeMap<NamespacedKey, CustomAdvancement>,
    progresses: Vec<PlayerProgress>,
    next_handle: u64,
    revoked_before: BTreeMap<String, u64>,
    plugin_quota: usize,
    global_quota: usize,
}

impl Default for AdvancementEngine {
    fn default() -> Self {
        Self::new()
    }
}

impl AdvancementEngine {
    pub fn new() -> Self {
        Self::with_quotas(DEFAULT_PLUGIN_QUOTA, DEFAULT_GLOBAL_QUOTA)
    }

    pub fn with_quotas(plugin_quota: usize, global_quota: usize) -> Self {
        Self {
            records: BTreeMap::new(),
            registered: BTreeMap::new(),
            progresses: Vec::new(),
            next_handle: 0,
            revoked_before: BTreeMap::new(),
            plugin_quota,
            global_quota,
        }
    }

    pub fn awarded_count(&self, owner: &AdvancementOwner) -> usize {
        self.records
            .values()
            .filter(|record| record.plugin.as_str() == owner.plugin_name())
            .count()
    }

    pub fn custom_advancement(&self, key: &NamespacedKey) -> Option<&CustomAdvancement> {
        self.registered.get(key)
    }

    #[doc(hidden)]
    #[deprecated(
        since = "8.1.1",
        note = "host-internal teardown; use AdvancementHost::cleanup_plugin"
    )]
    pub fn cleanup_plugin_direct(&mut self, plugin: &str) -> usize {
        self.revoked_before
            .insert(plugin.to_owned(), owner_generation_ceiling());
        let before = self.records.len() + self.registered.len() + self.progresses.len();
        self.records
            .retain(|_, record| record.plugin.as_str() != plugin);
        self.registered
            .retain(|_, item| item.plugin.as_str() != plugin);
        self.progresses
            .retain(|entry| entry.plugin.as_str() != plugin);
        let after = self.records.len() + self.registered.len() + self.progresses.len();
        before - after
    }

    pub fn register_advancement(
        &mut self,
        owner: &AdvancementOwner,
        advancement: NamespacedKey,
        criteria: &[&str],
    ) -> SdkResult<()> {
        self.register_inner(owner, advancement, criteria)
    }

    pub fn grant_criterion(
        &mut self,
        owner: &AdvancementOwner,
        player: PlayerId,
        advancement: &NamespacedKey,
        criterion: &str,
    ) -> SdkResult<bool> {
        self.grant_inner(owner, player, advancement, criterion)
    }

    pub fn revoke_criterion(
        &mut self,
        owner: &AdvancementOwner,
        player: PlayerId,
        advancement: &NamespacedKey,
        criterion: &str,
    ) -> SdkResult<bool> {
        self.revoke_inner(owner, player, advancement, criterion)
    }

    fn is_stale(&self, owner: &AdvancementOwner) -> bool {
        self.revoked_before
            .get(owner.plugin_name())
            .is_some_and(|cutoff| owner.generation() <= *cutoff)
    }

    fn ensure_owner(&self, owner: &AdvancementOwner) -> SdkResult<()> {
        if self.is_stale(owner) {
            Err(SdkError::Schedule(ScheduleError::OwnerRevoked))
        } else {
            Ok(())
        }
    }

    fn record_quota_exceeded(&self, plugin: &str) -> bool {
        self.records
            .values()
            .filter(|record| record.plugin.as_str() == plugin)
            .count()
            >= self.plugin_quota
            || self.records.len() >= self.global_quota
    }

    fn registration_quota_exceeded(&self, plugin: &str) -> bool {
        self.registered
            .values()
            .filter(|item| item.plugin.as_str() == plugin)
            .count()
            >= self.plugin_quota
            || self.registered.len() >= self.global_quota
    }

    fn progress_quota_exceeded(&self, plugin: &str) -> bool {
        self.progresses
            .iter()
            .filter(|entry| entry.plugin.as_str() == plugin)
            .count()
            >= self.plugin_quota
            || self.progresses.len() >= self.global_quota
    }

    fn register_inner(
        &mut self,
        owner: &AdvancementOwner,
        advancement: NamespacedKey,
        criteria: &[&str],
    ) -> SdkResult<()> {
        self.ensure_owner(owner)?;
        let plugin = owner.plugin_name().to_owned();
        if self
            .registered
            .get(&advancement)
            .is_some_and(|existing| existing.plugin != plugin)
        {
            return Err(SdkError::PermissionDenied {
                node: "advancement.register".to_owned(),
            });
        }
        let criteria: BTreeSet<String> = criteria
            .iter()
            .map(|criterion| (*criterion).to_owned())
            .collect();
        if criteria.is_empty() {
            return Err(SdkError::InvalidArgument(
                "advancement requires at least one criterion".to_owned(),
            ));
        }
        if criteria.len() > MAX_CRITERIA_PER_ADVANCEMENT {
            return Err(SdkError::InvalidArgument(format!(
                "advancement criteria exceed cap of {MAX_CRITERIA_PER_ADVANCEMENT}"
            )));
        }
        let re_registration = self.registered.contains_key(&advancement);
        if !re_registration && self.registration_quota_exceeded(&plugin) {
            return Err(SdkError::PluginError(
                "advancement registration quota exceeded".to_owned(),
            ));
        }
        if re_registration {
            self.progresses
                .retain(|entry| entry.plugin != plugin || entry.key != advancement);
        }
        self.registered.insert(
            advancement.clone(),
            CustomAdvancement {
                key: advancement,
                plugin,
                criteria,
            },
        );
        Ok(())
    }

    fn grant_inner(
        &mut self,
        owner: &AdvancementOwner,
        player: PlayerId,
        advancement: &NamespacedKey,
        criterion: &str,
    ) -> SdkResult<bool> {
        self.ensure_owner(owner)?;
        let plugin = owner.plugin_name().to_owned();
        if let Some(index) = self.progresses.iter().position(|entry| {
            entry.plugin == plugin && entry.player == player && &entry.key == advancement
        }) {
            return Ok(self.progresses[index].progress.award(criterion));
        }
        let criteria = if let Some(registered) = self.registered.get(advancement) {
            if registered.plugin != plugin {
                return Err(SdkError::PermissionDenied {
                    node: "advancement.register".to_owned(),
                });
            }
            registered.criteria.clone()
        } else {
            return Ok(false);
        };
        if !criteria.contains(criterion) {
            return Ok(false);
        }
        if self.progress_quota_exceeded(&plugin) {
            return Err(SdkError::PluginError(
                "advancement progress quota exceeded".to_owned(),
            ));
        }
        let mut progress = AdvancementProgress::new(advancement.clone(), criteria);
        let changed = progress.award(criterion);
        self.progresses.push(PlayerProgress {
            plugin,
            player,
            key: advancement.clone(),
            progress,
        });
        Ok(changed)
    }

    fn revoke_inner(
        &mut self,
        owner: &AdvancementOwner,
        player: PlayerId,
        advancement: &NamespacedKey,
        criterion: &str,
    ) -> SdkResult<bool> {
        self.ensure_owner(owner)?;
        let plugin = owner.plugin_name();
        let Some(index) = self.progresses.iter().position(|entry| {
            entry.plugin.as_str() == plugin && entry.player == player && &entry.key == advancement
        }) else {
            return Ok(false);
        };
        Ok(self.progresses[index].progress.revoke(criterion))
    }
}

impl AdvancementHost for AdvancementEngine {
    fn award_advancement(
        &mut self,
        owner: &AdvancementOwner,
        request: AdvancementRequest,
    ) -> SdkResult<AdvancementHandle> {
        self.ensure_owner(owner)?;
        let plugin = owner.plugin_name().to_owned();
        let existing_handle = self.records.iter().find_map(|(handle, record)| {
            (record.plugin == plugin
                && record.request.player == request.player
                && record.request.advancement == request.advancement)
                .then_some(*handle)
        });
        if existing_handle.is_none() && self.record_quota_exceeded(&plugin) {
            return Err(SdkError::PluginError(
                "advancement award quota exceeded".to_owned(),
            ));
        }
        let key = request.advancement.clone();
        let index = self.progresses.iter().position(|entry| {
            entry.plugin == plugin && entry.player == request.player && entry.key == key
        });
        let mut progress = if let Some(index) = index {
            self.progresses[index].progress.clone()
        } else {
            if self.progress_quota_exceeded(&plugin) {
                return Err(SdkError::PluginError(
                    "advancement progress quota exceeded".to_owned(),
                ));
            }
            let criteria = if let Some(registered) = self.registered.get(&request.advancement) {
                if registered.plugin != plugin {
                    return Err(SdkError::PermissionDenied {
                        node: "advancement.register".to_owned(),
                    });
                }
                registered.criteria.clone()
            } else {
                request
                    .criterion
                    .iter()
                    .cloned()
                    .collect::<BTreeSet<String>>()
            };
            AdvancementProgress::new(key.clone(), criteria)
        };
        if let Some(criterion) = &request.criterion {
            let known = progress.awarded_criteria().contains(criterion)
                || progress.remaining_criteria().contains(criterion);
            if !known {
                return Err(SdkError::InvalidArgument(format!(
                    "unknown advancement criterion: {criterion}"
                )));
            }
            progress.award(criterion);
        } else {
            let remaining: Vec<String> = progress.remaining_criteria().iter().cloned().collect();
            for criterion in remaining {
                progress.award(&criterion);
            }
        }
        if let Some(index) = index {
            self.progresses[index].progress = progress;
        } else {
            self.progresses.push(PlayerProgress {
                plugin: plugin.clone(),
                player: request.player,
                key: key.clone(),
                progress,
            });
        }
        let handle = if let Some(handle) = existing_handle {
            handle
        } else {
            let handle = AdvancementHandle(self.next_handle);
            self.next_handle = self.next_handle.saturating_add(1);
            self.records
                .insert(handle, AdvancementRecord { plugin, request });
            handle
        };
        Ok(handle)
    }

    fn revoke_advancement(
        &mut self,
        owner: &AdvancementOwner,
        handle: AdvancementHandle,
    ) -> SdkResult<bool> {
        self.ensure_owner(owner)?;
        let plugin = owner.plugin_name().to_owned();
        let Some(record) = self.records.get(&handle) else {
            return Ok(false);
        };
        if record.plugin != plugin {
            return Err(SdkError::PermissionDenied {
                node: "advancement.handle".to_owned(),
            });
        }
        let player = record.request.player;
        let advancement = record.request.advancement.clone();
        self.records.remove(&handle);
        let still_awarded = self.records.values().any(|record| {
            record.plugin == plugin
                && record.request.player == player
                && record.request.advancement == advancement
        });
        if !still_awarded {
            self.progresses.retain(|entry| {
                !(entry.plugin == plugin && entry.player == player && entry.key == advancement)
            });
        }
        Ok(true)
    }

    fn advancement_progress(
        &self,
        owner: &AdvancementOwner,
        player: PlayerId,
        advancement: &NamespacedKey,
    ) -> Option<AdvancementProgress> {
        if self.is_stale(owner) {
            return None;
        }
        self.progresses
            .iter()
            .find(|entry| {
                entry.plugin.as_str() == owner.plugin_name()
                    && entry.player == player
                    && &entry.key == advancement
            })
            .map(|entry| entry.progress.clone())
    }

    fn advancement_count(&self, owner: &AdvancementOwner) -> usize {
        self.awarded_count(owner)
    }

    fn register_advancement(
        &mut self,
        owner: &AdvancementOwner,
        advancement: NamespacedKey,
        criteria: &[&str],
    ) -> SdkResult<()> {
        AdvancementEngine::register_advancement(self, owner, advancement, criteria)
    }

    fn grant_criterion(
        &mut self,
        owner: &AdvancementOwner,
        player: PlayerId,
        advancement: &NamespacedKey,
        criterion: &str,
    ) -> SdkResult<bool> {
        AdvancementEngine::grant_criterion(self, owner, player, advancement, criterion)
    }

    fn revoke_criterion(
        &mut self,
        owner: &AdvancementOwner,
        player: PlayerId,
        advancement: &NamespacedKey,
        criterion: &str,
    ) -> SdkResult<bool> {
        AdvancementEngine::revoke_criterion(self, owner, player, advancement, criterion)
    }

    #[allow(deprecated)]
    fn cleanup_plugin(&mut self, _token: &HostTeardownToken, plugin: &str) -> usize {
        self.cleanup_plugin_direct(plugin)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::error::SdkResult;

    #[test]
    fn award_revoke_and_cleanup_are_owner_bound() -> SdkResult<()> {
        let owner = AdvancementOwner::new("quests");
        let intruder = AdvancementOwner::new("rogue");
        let player = PlayerId(1);
        let key = NamespacedKey::minecraft("story/mine_stone")?;
        let mut engine = AdvancementEngine::new();
        let handle = engine.award_advancement(
            &owner,
            AdvancementRequest::new(player, key.clone()).with_criterion("get_stone"),
        )?;
        assert_eq!(engine.advancement_count(&owner), 1);
        assert_eq!(engine.advancement_count(&intruder), 0);
        assert!(matches!(
            engine.revoke_advancement(&intruder, handle),
            Err(SdkError::PermissionDenied { .. })
        ));
        let progress = engine
            .advancement_progress(&owner, player, &key)
            .ok_or_else(|| SdkError::InvalidArgument("missing progress".to_owned()))?;
        assert!(progress.awarded_criteria().contains("get_stone"));
        assert_eq!(
            engine.cleanup_plugin(&HostTeardownToken::new(), "quests"),
            2
        );
        assert_eq!(
            engine.cleanup_plugin(&HostTeardownToken::new(), "quests"),
            0
        );
        Ok(())
    }

    #[test]
    fn stale_owner_is_revoked_and_fresh_owner_is_accepted() -> SdkResult<()> {
        let owner = AdvancementOwner::new("quests");
        let player = PlayerId(3);
        let key = NamespacedKey::minecraft("story/stale")?;
        let mut engine = AdvancementEngine::new();
        let handle = engine.award_advancement(
            &owner,
            AdvancementRequest::new(player, key.clone()).with_criterion("mine"),
        )?;
        assert_eq!(
            engine.cleanup_plugin(&HostTeardownToken::new(), "quests"),
            2
        );
        assert!(engine.advancement_progress(&owner, player, &key).is_none());
        assert!(matches!(
            engine.award_advancement(
                &owner,
                AdvancementRequest::new(player, key.clone()).with_criterion("mine")
            ),
            Err(SdkError::Schedule(ScheduleError::OwnerRevoked))
        ));
        assert!(matches!(
            engine.revoke_advancement(&owner, handle),
            Err(SdkError::Schedule(ScheduleError::OwnerRevoked))
        ));
        assert!(matches!(
            engine.grant_criterion(&owner, player, &key, "mine"),
            Err(SdkError::Schedule(ScheduleError::OwnerRevoked))
        ));

        let fresh = AdvancementOwner::new("quests");
        let fresh_handle = engine.award_advancement(
            &fresh,
            AdvancementRequest::new(player, key.clone()).with_criterion("mine"),
        )?;
        assert_ne!(fresh_handle, handle);
        assert!(engine.advancement_progress(&fresh, player, &key).is_some());
        Ok(())
    }

    #[test]
    fn custom_advancement_criteria_and_registration_quotas() -> SdkResult<()> {
        let owner = AdvancementOwner::new("quests");
        let rogue = AdvancementOwner::new("rogue");
        let third = AdvancementOwner::new("third");
        let player = PlayerId(7);
        let key_one = NamespacedKey::minecraft("custom/one")?;
        let key_two = NamespacedKey::minecraft("custom/two")?;
        let key_three = NamespacedKey::minecraft("custom/three")?;
        let mut engine = AdvancementEngine::with_quotas(1, 2);

        engine.register_advancement(&owner, key_one.clone(), &["a", "b"])?;
        assert!(matches!(
            engine.register_advancement(&rogue, key_one.clone(), &["x"]),
            Err(SdkError::PermissionDenied { .. })
        ));
        engine.register_advancement(&rogue, key_two.clone(), &["x"])?;
        assert!(matches!(
            engine.register_advancement(&owner, key_three.clone(), &["y"]),
            Err(SdkError::PluginError(_))
        ));
        assert!(matches!(
            engine.register_advancement(&third, key_three.clone(), &["y"]),
            Err(SdkError::PluginError(_))
        ));
        assert!(matches!(
            engine.grant_criterion(&rogue, player, &key_one, "a"),
            Err(SdkError::PermissionDenied { .. })
        ));

        assert!(!engine.grant_criterion(&owner, player, &key_one, "unknown")?);
        assert!(engine.grant_criterion(&owner, player, &key_one, "a")?);
        assert!(!engine.grant_criterion(&owner, player, &key_one, "a")?);
        let partial = engine
            .advancement_progress(&owner, player, &key_one)
            .ok_or_else(|| SdkError::InvalidArgument("missing progress".to_owned()))?;
        assert!(partial.awarded_criteria().contains("a"));
        assert!(!partial.is_done());
        assert!(engine.grant_criterion(&owner, player, &key_one, "b")?);
        let done = engine
            .advancement_progress(&owner, player, &key_one)
            .ok_or_else(|| SdkError::InvalidArgument("missing progress".to_owned()))?;
        assert!(done.is_done());
        assert!(engine.revoke_criterion(&owner, player, &key_one, "b")?);
        assert!(!engine.revoke_criterion(&owner, player, &key_one, "b")?);
        let revoked = engine
            .advancement_progress(&owner, player, &key_one)
            .ok_or_else(|| SdkError::InvalidArgument("missing progress".to_owned()))?;
        assert!(!revoked.is_done());
        assert!(revoked.remaining_criteria().contains("b"));

        engine.register_advancement(&owner, key_one.clone(), &["a", "c"])?;
        let updated = engine
            .custom_advancement(&key_one)
            .ok_or_else(|| SdkError::InvalidArgument("missing registration".to_owned()))?;
        assert!(updated.criteria.contains("c"));
        assert!(!updated.criteria.contains("b"));
        assert_eq!(
            engine.cleanup_plugin(&HostTeardownToken::new(), "quests"),
            1
        );
        assert_eq!(engine.cleanup_plugin(&HostTeardownToken::new(), "rogue"), 1);
        assert_eq!(engine.cleanup_plugin(&HostTeardownToken::new(), "rogue"), 0);
        Ok(())
    }

    #[test]
    fn award_quotas_bound_plugins_and_global_engine() -> SdkResult<()> {
        let owner = AdvancementOwner::new("quests");
        let rogue = AdvancementOwner::new("rogue");
        let third = AdvancementOwner::new("third");
        let player = PlayerId(9);
        let key_one = NamespacedKey::minecraft("custom/quota_one")?;
        let key_two = NamespacedKey::minecraft("custom/quota_two")?;
        let key_three = NamespacedKey::minecraft("custom/quota_three")?;
        let mut engine = AdvancementEngine::with_quotas(1, 2);

        engine.award_advancement(&owner, AdvancementRequest::new(player, key_one))?;
        assert!(matches!(
            engine.award_advancement(&owner, AdvancementRequest::new(player, key_two.clone())),
            Err(SdkError::PluginError(_))
        ));
        engine.award_advancement(&rogue, AdvancementRequest::new(player, key_two))?;
        assert!(matches!(
            engine.award_advancement(&third, AdvancementRequest::new(player, key_three)),
            Err(SdkError::PluginError(_))
        ));
        Ok(())
    }
    #[test]
    fn duplicate_awards_share_quota_and_reregistration_clears_progress() -> SdkResult<()> {
        let owner = AdvancementOwner::new("quests");
        let player = PlayerId(11);
        let key = NamespacedKey::minecraft("custom/duplicate")?;
        let mut engine = AdvancementEngine::with_quotas(1, 1);
        let first = engine.award_advancement(
            &owner,
            AdvancementRequest::new(player, key.clone()).with_criterion("a"),
        )?;
        let second = engine.award_advancement(
            &owner,
            AdvancementRequest::new(player, key.clone()).with_criterion("a"),
        )?;
        assert_eq!(first, second);
        assert_eq!(engine.awarded_count(&owner), 1);
        assert_eq!(
            engine.cleanup_plugin(&HostTeardownToken::new(), "quests"),
            2
        );

        let mut engine = AdvancementEngine::with_quotas(2, 2);
        let registration = NamespacedKey::minecraft("custom/progress")?;
        engine.register_advancement(&owner, registration.clone(), &["a", "b"])?;
        assert!(engine.grant_criterion(&owner, player, &registration, "a")?);
        assert!(
            engine
                .advancement_progress(&owner, player, &registration)
                .is_some()
        );
        engine.register_advancement(&owner, registration.clone(), &["a", "c"])?;
        assert!(
            engine
                .advancement_progress(&owner, player, &registration)
                .is_none()
        );
        Ok(())
    }
}
