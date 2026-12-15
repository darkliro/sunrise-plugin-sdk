//! Owner-bound advancement capability.

use std::collections::BTreeMap;

use crate::capabilities::HostTeardownToken;
use crate::error::{ScheduleError, SdkError, SdkResult};
use crate::identity::PlayerId;
use crate::pdc::NamespacedKey;
use crate::plugin::owner_generation_ceiling;
use crate::progression::AdvancementProgress;

pub use crate::capabilities::AdvancementOwner;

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

    fn cleanup_plugin(&mut self, _token: &HostTeardownToken, plugin: &str) -> usize;
}

struct AdvancementRecord {
    plugin: String,
    request: AdvancementRequest,
    progress: AdvancementProgress,
}

pub struct AdvancementEngine {
    records: BTreeMap<AdvancementHandle, AdvancementRecord>,
    next_handle: u64,
    revoked_before: BTreeMap<String, u64>,
}

impl Default for AdvancementEngine {
    fn default() -> Self {
        Self::new()
    }
}

impl AdvancementEngine {
    pub fn new() -> Self {
        Self {
            records: BTreeMap::new(),
            next_handle: 0,
            revoked_before: BTreeMap::new(),
        }
    }

    pub fn awarded_count(&self, owner: &AdvancementOwner) -> usize {
        self.records
            .values()
            .filter(|record| record.plugin == owner.plugin_name())
            .count()
    }

    pub fn cleanup_plugin_direct(&mut self, plugin: &str) -> usize {
        self.revoked_before
            .insert(plugin.to_owned(), owner_generation_ceiling());
        let before = self.records.len();
        self.records.retain(|_, record| record.plugin != plugin);
        before - self.records.len()
    }

    fn ensure_owner(&self, owner: &AdvancementOwner) -> SdkResult<()> {
        if self
            .revoked_before
            .get(owner.plugin_name())
            .is_some_and(|cutoff| owner.generation() <= *cutoff)
        {
            return Err(SdkError::Schedule(ScheduleError::OwnerRevoked));
        }
        Ok(())
    }
}

impl AdvancementHost for AdvancementEngine {
    fn award_advancement(
        &mut self,
        owner: &AdvancementOwner,
        request: AdvancementRequest,
    ) -> SdkResult<AdvancementHandle> {
        self.ensure_owner(owner)?;
        let criteria = request.criterion.iter().cloned();
        let mut progress = AdvancementProgress::new(request.advancement.clone(), criteria);
        if let Some(criterion) = &request.criterion {
            progress.award(criterion);
        }
        let handle = AdvancementHandle(self.next_handle);
        self.next_handle = self.next_handle.saturating_add(1);
        self.records.insert(
            handle,
            AdvancementRecord {
                plugin: owner.plugin_name().to_owned(),
                request,
                progress,
            },
        );
        Ok(handle)
    }

    fn revoke_advancement(
        &mut self,
        owner: &AdvancementOwner,
        handle: AdvancementHandle,
    ) -> SdkResult<bool> {
        self.ensure_owner(owner)?;
        if let Some(record) = self.records.get(&handle) {
            if record.plugin != owner.plugin_name() {
                return Err(SdkError::PermissionDenied {
                    node: "advancement.handle".to_owned(),
                });
            }
            self.records.remove(&handle);
            return Ok(true);
        }
        Ok(false)
    }

    fn advancement_progress(
        &self,
        owner: &AdvancementOwner,
        player: PlayerId,
        advancement: &NamespacedKey,
    ) -> Option<AdvancementProgress> {
        if self
            .revoked_before
            .get(owner.plugin_name())
            .is_some_and(|cutoff| owner.generation() <= *cutoff)
        {
            return None;
        }
        self.records
            .values()
            .filter(|record| {
                record.plugin == owner.plugin_name()
                    && record.request.player == player
                    && &record.request.advancement == advancement
            })
            .next_back()
            .map(|record| record.progress.clone())
    }

    fn advancement_count(&self, owner: &AdvancementOwner) -> usize {
        self.awarded_count(owner)
    }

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
        assert!(matches!(
            engine.revoke_advancement(&intruder, handle),
            Err(SdkError::PermissionDenied { .. })
        ));
        let progress = engine
            .advancement_progress(&owner, player, &key)
            .ok_or_else(|| SdkError::InvalidArgument("missing progress".to_owned()))?;
        assert!(progress.awarded_criteria().contains("get_stone"));
        assert_eq!(engine.cleanup_plugin_direct("quests"), 1);
        Ok(())
    }
}
