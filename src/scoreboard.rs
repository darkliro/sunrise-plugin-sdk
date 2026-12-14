use std::collections::{BTreeMap, BTreeSet};

use crate::component::{Component, NamedColor};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
#[non_exhaustive]
pub enum DisplaySlot {
    Sidebar,
    PlayerList,
    BelowName,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
#[non_exhaustive]
pub enum ObjectiveRenderType {
    #[default]
    Integer,
    Hearts,
}

#[derive(Clone, Debug, PartialEq, Eq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct Objective {
    pub name: String,
    pub criteria: String,
    pub display_name: Component,
    pub display_slot: Option<DisplaySlot>,
    pub render_type: ObjectiveRenderType,
    pub scores: BTreeMap<String, i32>,
}

impl Objective {
    pub fn new(
        name: impl Into<String>,
        criteria: impl Into<String>,
        display_name: Component,
    ) -> Self {
        Self {
            name: name.into(),
            criteria: criteria.into(),
            display_name,
            display_slot: None,
            render_type: ObjectiveRenderType::Integer,
            scores: BTreeMap::new(),
        }
    }

    pub fn set_score(&mut self, entry: impl Into<String>, score: i32) {
        self.scores.insert(entry.into(), score);
    }

    pub fn get_score(&self, entry: &str) -> Option<i32> {
        self.scores.get(entry).copied()
    }

    pub fn reset_score(&mut self, entry: &str) -> Option<i32> {
        self.scores.remove(entry)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
#[non_exhaustive]
pub enum TeamOption {
    NameTagVisibility,
    DeathMessageVisibility,
    CollisionRule,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
#[non_exhaustive]
pub enum TeamOptionStatus {
    Always,
    Never,
    ForOtherTeams,
    ForOwnTeam,
}

#[derive(Clone, Debug, PartialEq, Eq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct Team {
    pub name: String,
    pub display_name: Component,
    pub prefix: Component,
    pub suffix: Component,
    pub color: Option<NamedColor>,
    pub allow_friendly_fire: bool,
    pub can_see_friendly_invisibles: bool,
    pub entries: BTreeSet<String>,
    pub options: BTreeMap<TeamOption, TeamOptionStatus>,
}

impl Team {
    pub fn new(name: impl Into<String>) -> Self {
        let name = name.into();
        let display_name = Component::text(name.clone());
        Self {
            name,
            display_name,
            prefix: Component::empty(),
            suffix: Component::empty(),
            color: None,
            allow_friendly_fire: true,
            can_see_friendly_invisibles: false,
            entries: BTreeSet::new(),
            options: BTreeMap::new(),
        }
    }

    pub fn add_entry(&mut self, entry: impl Into<String>) -> bool {
        self.entries.insert(entry.into())
    }

    pub fn remove_entry(&mut self, entry: &str) -> bool {
        self.entries.remove(entry)
    }

    pub fn has_entry(&self, entry: &str) -> bool {
        self.entries.contains(entry)
    }

    pub fn set_option(&mut self, option: TeamOption, status: TeamOptionStatus) {
        self.options.insert(option, status);
    }

    pub fn get_option(&self, option: TeamOption) -> Option<TeamOptionStatus> {
        self.options.get(&option).copied()
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct Scoreboard {
    pub objectives: BTreeMap<String, Objective>,
    pub teams: BTreeMap<String, Team>,
}

impl Scoreboard {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn register_objective(
        &mut self,
        name: impl Into<String>,
        criteria: impl Into<String>,
        display_name: Component,
    ) -> &mut Objective {
        let name = name.into();
        let objective = Objective::new(name.clone(), criteria, display_name);
        self.objectives.entry(name).or_insert(objective)
    }

    pub fn get_objective(&self, name: &str) -> Option<&Objective> {
        self.objectives.get(name)
    }

    pub fn get_objective_mut(&mut self, name: &str) -> Option<&mut Objective> {
        self.objectives.get_mut(name)
    }

    pub fn unregister_objective(&mut self, name: &str) -> Option<Objective> {
        self.objectives.remove(name)
    }

    pub fn register_team(&mut self, name: impl Into<String>) -> &mut Team {
        let name = name.into();
        let team = Team::new(name.clone());
        self.teams.entry(name).or_insert(team)
    }

    pub fn get_team(&self, name: &str) -> Option<&Team> {
        self.teams.get(name)
    }

    pub fn get_team_mut(&mut self, name: &str) -> Option<&mut Team> {
        self.teams.get_mut(name)
    }

    pub fn unregister_team(&mut self, name: &str) -> Option<Team> {
        self.teams.remove(name)
    }

    pub fn entry_team(&self, entry: &str) -> Option<&Team> {
        self.teams.values().find(|team| team.has_entry(entry))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn objective_scores_and_slots() {
        let mut board = Scoreboard::new();
        let obj = board.register_objective("kills", "playerKillCount", Component::text("Kills"));
        obj.display_slot = Some(DisplaySlot::Sidebar);
        obj.render_type = ObjectiveRenderType::Hearts;
        obj.set_score("Alex", 5);
        obj.set_score("Steve", 3);

        let Some(fetched) = board.get_objective("kills") else {
            panic!("expected objective kills");
        };
        assert_eq!(fetched.display_slot, Some(DisplaySlot::Sidebar));
        assert_eq!(fetched.render_type, ObjectiveRenderType::Hearts);
        assert_eq!(fetched.get_score("Alex"), Some(5));
        assert_eq!(fetched.get_score("Steve"), Some(3));
        assert_eq!(fetched.get_score("Nobody"), None);

        if let Some(obj_mut) = board.get_objective_mut("kills") {
            assert_eq!(obj_mut.reset_score("Alex"), Some(5));
            assert_eq!(obj_mut.get_score("Alex"), None);
        }
    }

    #[test]
    fn team_entries_options_and_lookup() {
        let mut board = Scoreboard::new();
        let team = board.register_team("red");
        team.color = Some(NamedColor::Red);
        team.prefix = Component::text("[RED] ");
        team.allow_friendly_fire = false;
        team.can_see_friendly_invisibles = true;
        team.set_option(TeamOption::CollisionRule, TeamOptionStatus::ForOtherTeams);
        assert!(team.add_entry("Alex"));
        assert!(!team.add_entry("Alex"));

        let Some(found) = board.entry_team("Alex") else {
            panic!("expected Alex to belong to a team");
        };
        assert_eq!(found.name, "red");
        assert_eq!(found.color, Some(NamedColor::Red));
        assert_eq!(
            found.get_option(TeamOption::CollisionRule),
            Some(TeamOptionStatus::ForOtherTeams)
        );
        assert_eq!(board.entry_team("Steve"), None);

        if let Some(team_mut) = board.get_team_mut("red") {
            assert!(team_mut.remove_entry("Alex"));
        }
        assert_eq!(board.entry_team("Alex"), None);
    }
}
