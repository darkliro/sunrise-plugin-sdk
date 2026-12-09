use std::collections::HashMap;
use std::fmt;

use crate::actor::{CommandActor, MessageSink};
use crate::error::{SdkError, SdkResult};
use crate::permission::PermissionProvider;
use crate::plugin::CommandResult;

#[derive(Clone, Debug, PartialEq, Eq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct ArgSpec {
    pub name: String,
    pub required: bool,
    pub suggestions: Vec<String>,
}

impl ArgSpec {
    #[must_use]
    pub fn new(name: impl Into<String>, required: bool) -> Self {
        Self {
            name: name.into(),
            required,
            suggestions: Vec::new(),
        }
    }

    #[must_use]
    pub fn required(name: impl Into<String>) -> Self {
        Self::new(name, true)
    }

    #[must_use]
    pub fn optional(name: impl Into<String>) -> Self {
        Self::new(name, false)
    }

    #[must_use]
    pub fn with_suggestions<I, S>(mut self, suggestions: I) -> Self
    where
        I: IntoIterator<Item = S>,
        S: Into<String>,
    {
        self.suggestions = suggestions.into_iter().map(Into::into).collect();
        self
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct CommandSpec {
    pub name: String,
    pub aliases: Vec<String>,
    pub permission: Option<String>,
    pub usage: String,
    pub description: String,
    pub args: Vec<ArgSpec>,
    pub subcommands: Vec<CommandSpec>,
}

impl CommandSpec {
    #[must_use]
    pub fn new(name: impl Into<String>) -> Self {
        Self {
            name: name.into(),
            aliases: Vec::new(),
            permission: None,
            usage: String::new(),
            description: String::new(),
            args: Vec::new(),
            subcommands: Vec::new(),
        }
    }

    #[must_use]
    pub fn alias(mut self, alias: impl Into<String>) -> Self {
        self.aliases.push(alias.into());
        self
    }

    #[must_use]
    pub fn permission(mut self, permission: impl Into<String>) -> Self {
        self.permission = Some(permission.into());
        self
    }

    #[must_use]
    pub fn usage(mut self, usage: impl Into<String>) -> Self {
        self.usage = usage.into();
        self
    }

    #[must_use]
    pub fn description(mut self, description: impl Into<String>) -> Self {
        self.description = description.into();
        self
    }

    #[must_use]
    pub fn arg(mut self, arg: ArgSpec) -> Self {
        self.args.push(arg);
        self
    }

    #[must_use]
    pub fn subcommand(mut self, subcommand: CommandSpec) -> Self {
        self.subcommands.push(subcommand);
        self
    }

    fn min_required_args(&self) -> usize {
        self.args.iter().filter(|a| a.required).count()
    }

    fn usage_or_default(&self) -> String {
        if self.usage.is_empty() {
            format!("/{}", self.name)
        } else {
            self.usage.clone()
        }
    }

    fn find_subcommand(&self, token_lower: &str) -> Option<&CommandSpec> {
        self.subcommands.iter().find(|sub| {
            sub.name.eq_ignore_ascii_case(token_lower)
                || sub
                    .aliases
                    .iter()
                    .any(|a| a.eq_ignore_ascii_case(token_lower))
        })
    }
}

#[derive(Clone, Copy, Debug)]
pub struct CommandContext<'a> {
    pub actor: &'a CommandActor,
    pub label: &'a str,
    pub args: &'a [String],
}

pub type CommandHandler =
    Box<dyn Fn(&CommandContext<'_>, &mut dyn MessageSink) -> CommandResult + Send + Sync>;

struct RegisteredCommand {
    spec: CommandSpec,
    handler: CommandHandler,
}

#[derive(Default)]
pub struct CommandDispatcher {
    commands: HashMap<String, RegisteredCommand>,
    aliases: HashMap<String, String>,
    owners: HashMap<String, String>,
}

impl fmt::Debug for CommandDispatcher {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("CommandDispatcher")
            .field("commands", &self.commands.len())
            .field("aliases", &self.aliases.len())
            .finish()
    }
}

impl CommandDispatcher {
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    pub fn register(&mut self, spec: CommandSpec, handler: CommandHandler) {
        self.insert(None, spec, handler);
    }

    pub fn register_for(
        &mut self,
        plugin: impl Into<String>,
        spec: CommandSpec,
        handler: CommandHandler,
    ) {
        self.insert(Some(plugin.into()), spec, handler);
    }

    pub fn unregister_plugin(&mut self, plugin: &str) -> usize {
        let primaries: Vec<String> = self
            .owners
            .iter()
            .filter_map(|(primary, owner)| (owner == plugin).then_some(primary.clone()))
            .collect();
        for primary in &primaries {
            self.remove_registered(primary);
        }
        primaries.len()
    }

    pub fn command_count(&self) -> usize {
        self.commands.len()
    }

    fn insert(&mut self, owner: Option<String>, spec: CommandSpec, handler: CommandHandler) {
        let primary = spec.name.to_ascii_lowercase();
        self.remove_registered(&primary);
        if let Some(owner) = owner {
            self.owners.insert(primary.clone(), owner);
        }
        for alias in &spec.aliases {
            let key = alias.to_ascii_lowercase();
            if key != primary {
                self.aliases.insert(key, primary.clone());
            }
        }
        self.commands
            .insert(primary, RegisteredCommand { spec, handler });
    }

    fn remove_registered(&mut self, primary: &str) {
        self.owners.remove(primary);
        if let Some(existing) = self.commands.remove(primary) {
            for old_alias in existing.spec.aliases {
                let key = old_alias.to_ascii_lowercase();
                if self.aliases.get(&key).map(String::as_str) == Some(primary) {
                    self.aliases.remove(&key);
                }
            }
        }
    }

    pub fn dispatch(
        &self,
        actor: &CommandActor,
        perms: &dyn PermissionProvider,
        raw_line: &str,
        sink: &mut dyn MessageSink,
    ) -> SdkResult<CommandResult> {
        let trimmed = raw_line.trim();
        let stripped = trimmed.strip_prefix('/').unwrap_or(trimmed);
        let tokens = tokenize(stripped);
        let Some((label, args)) = tokens.split_first() else {
            return Err(SdkError::CommandNotFound(String::new()));
        };

        let entry = self
            .lookup(label)
            .ok_or_else(|| SdkError::CommandNotFound(label.clone()))?;

        if let Some(perm) = entry.spec.permission.as_deref() {
            actor.require_permission(perms, perm)?;
        }

        if let Some(usage) = validate_spec_chain(&entry.spec, args, actor, perms)? {
            return Ok(CommandResult::Usage(usage));
        }

        let ctx = CommandContext {
            actor,
            label: label.as_str(),
            args,
        };
        Ok((entry.handler)(&ctx, sink))
    }

    #[must_use]
    pub fn tab_complete(
        &self,
        actor: &CommandActor,
        perms: &dyn PermissionProvider,
        partial_line: &str,
    ) -> Vec<String> {
        let stripped = partial_line.strip_prefix('/').unwrap_or(partial_line);
        let ends_with_space = stripped.chars().last().is_some_and(char::is_whitespace);
        let tokens = tokenize(stripped);

        if tokens.is_empty() || (tokens.len() == 1 && !ends_with_space) {
            let prefix = tokens
                .first()
                .map(|s| s.to_ascii_lowercase())
                .unwrap_or_default();
            let mut results = Vec::new();
            for entry in self.commands.values() {
                if !has_spec_permission(&entry.spec, actor, perms) {
                    continue;
                }
                if entry.spec.name.to_ascii_lowercase().starts_with(&prefix) {
                    results.push(entry.spec.name.clone());
                }
                for alias in &entry.spec.aliases {
                    if alias.to_ascii_lowercase().starts_with(&prefix) {
                        results.push(alias.clone());
                    }
                }
            }
            results.sort();
            results.dedup();
            return results;
        }

        let Some((label, rest)) = tokens.split_first() else {
            return Vec::new();
        };
        let Some(entry) = self.lookup(label) else {
            return Vec::new();
        };
        if !has_spec_permission(&entry.spec, actor, perms) {
            return Vec::new();
        }

        let (completed_args, current_prefix) = if ends_with_space {
            (rest, String::new())
        } else if let Some((last, init)) = rest.split_last() {
            (init, last.to_ascii_lowercase())
        } else {
            (rest, String::new())
        };

        let mut current_spec = &entry.spec;
        let mut consumed = 0usize;
        for arg in completed_args {
            if let Some(sub) = current_spec.find_subcommand(&arg.to_ascii_lowercase()) {
                if !has_spec_permission(sub, actor, perms) {
                    return Vec::new();
                }
                current_spec = sub;
                consumed += 1;
            } else {
                break;
            }
        }

        let arg_index = completed_args.len().saturating_sub(consumed);
        let mut results = Vec::new();

        if arg_index == 0 {
            for sub in &current_spec.subcommands {
                if !has_spec_permission(sub, actor, perms) {
                    continue;
                }
                if sub.name.to_ascii_lowercase().starts_with(&current_prefix) {
                    results.push(sub.name.clone());
                }
            }
        }

        if let Some(arg_spec) = current_spec.args.get(arg_index) {
            for suggestion in &arg_spec.suggestions {
                if suggestion.to_ascii_lowercase().starts_with(&current_prefix) {
                    results.push(suggestion.clone());
                }
            }
        }

        results.sort();
        results.dedup();
        results
    }

    fn lookup(&self, label: &str) -> Option<&RegisteredCommand> {
        let key = label.to_ascii_lowercase();
        if let Some(entry) = self.commands.get(&key) {
            return Some(entry);
        }
        let primary = self.aliases.get(&key)?;
        self.commands.get(primary)
    }
}

fn has_spec_permission(
    spec: &CommandSpec,
    actor: &CommandActor,
    perms: &dyn PermissionProvider,
) -> bool {
    spec.permission
        .as_deref()
        .is_none_or(|p| actor.has_permission(perms, p))
}

fn validate_spec_chain(
    spec: &CommandSpec,
    args: &[String],
    actor: &CommandActor,
    perms: &dyn PermissionProvider,
) -> SdkResult<Option<String>> {
    if let Some((first, rest)) = args.split_first()
        && let Some(sub) = spec.find_subcommand(&first.to_ascii_lowercase())
    {
        if let Some(perm) = sub.permission.as_deref() {
            actor.require_permission(perms, perm)?;
        }
        return validate_spec_chain(sub, rest, actor, perms);
    }

    if args.len() < spec.min_required_args() {
        return Ok(Some(spec.usage_or_default()));
    }
    Ok(None)
}

fn tokenize(input: &str) -> Vec<String> {
    let mut tokens = Vec::new();
    let mut current = String::new();
    let mut in_token = false;
    let mut quote: Option<char> = None;
    let mut chars = input.chars().peekable();

    while let Some(ch) = chars.next() {
        if let Some(q) = quote {
            if ch == '\\' {
                if let Some(&next) = chars.peek()
                    && (next == q || next == '\\')
                {
                    current.push(next);
                    chars.next();
                    continue;
                }
                current.push(ch);
            } else if ch == q {
                quote = None;
            } else {
                current.push(ch);
            }
        } else if ch == '"' || ch == '\'' {
            quote = Some(ch);
            in_token = true;
        } else if ch.is_whitespace() {
            if in_token {
                tokens.push(std::mem::take(&mut current));
                in_token = false;
            }
        } else {
            current.push(ch);
            in_token = true;
        }
    }

    if in_token {
        tokens.push(current);
    }

    tokens
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::actor::VecMessageSink;
    use crate::identity::{PlayerId, PlayerRef};
    use crate::permission::{AllowAll, DenyAll, MapPermissionProvider, Tristate};

    fn test_player(name: &str) -> (PlayerId, CommandActor) {
        let id = PlayerId::from_bytes([42; 16]);
        let actor = CommandActor::player(PlayerRef::new(id, name), None);
        (id, actor)
    }

    #[test]
    fn command_spec_builder_populates_fields() {
        let spec = CommandSpec::new("teleport")
            .alias("tp")
            .alias("tpo")
            .permission("sunrise.tp")
            .usage("/tp <player> [target]")
            .description("Teleport to a player")
            .arg(ArgSpec::required("player").with_suggestions(["Steve", "Alex"]))
            .arg(ArgSpec::optional("target"))
            .subcommand(CommandSpec::new("here").permission("sunrise.tp.here"));

        assert_eq!(spec.name, "teleport");
        assert_eq!(spec.aliases, vec!["tp", "tpo"]);
        assert_eq!(spec.permission.as_deref(), Some("sunrise.tp"));
        assert_eq!(spec.usage, "/tp <player> [target]");
        assert_eq!(spec.description, "Teleport to a player");
        assert_eq!(spec.args.len(), 2);
        assert!(spec.args[0].required);
        assert_eq!(spec.args[0].suggestions, vec!["Steve", "Alex"]);
        assert!(!spec.args[1].required);
        assert_eq!(spec.subcommands.len(), 1);
    }

    #[test]
    fn dispatch_strips_slash_resolves_alias_and_passes_quoted_args() {
        let mut dispatcher = CommandDispatcher::new();
        let spec = CommandSpec::new("broadcast")
            .alias("bc")
            .usage("/bc <message>")
            .arg(ArgSpec::required("message"));

        dispatcher.register(
            spec,
            Box::new(|ctx, sink| {
                sink.send_message(&format!("{}:{}", ctx.label, ctx.args.join("|")));
                CommandResult::Ok(Some("sent".to_owned()))
            }),
        );

        let mut sink = VecMessageSink::new();
        let res = dispatcher.dispatch(
            &CommandActor::console(),
            &AllowAll,
            r#"  /BC "hello world" 'from sunrise'  "#,
            &mut sink,
        );

        assert_eq!(res, Ok(CommandResult::Ok(Some("sent".to_owned()))));
        assert_eq!(sink.messages(), &["BC:hello world|from sunrise"]);
    }

    #[test]
    fn dispatch_unknown_and_empty_return_command_not_found() {
        let dispatcher = CommandDispatcher::new();
        let mut sink = VecMessageSink::new();

        assert_eq!(
            dispatcher.dispatch(&CommandActor::console(), &AllowAll, "   ", &mut sink),
            Err(SdkError::CommandNotFound(String::new()))
        );
        assert_eq!(
            dispatcher.dispatch(&CommandActor::console(), &AllowAll, "/nope", &mut sink),
            Err(SdkError::CommandNotFound("nope".to_owned()))
        );
    }

    #[test]
    fn dispatch_enforces_permission_and_min_required_args() {
        let mut dispatcher = CommandDispatcher::new();
        let spec = CommandSpec::new("kick")
            .permission("sunrise.kick")
            .usage("/kick <player> [reason]")
            .arg(ArgSpec::required("player"))
            .arg(ArgSpec::optional("reason"));

        dispatcher.register(spec, Box::new(|_ctx, _sink| CommandResult::Ok(None)));

        let (id, player) = test_player("Steve");
        let mut sink = VecMessageSink::new();

        assert_eq!(
            dispatcher.dispatch(&player, &DenyAll, "/kick Alex", &mut sink),
            Err(SdkError::PermissionDenied {
                node: "sunrise.kick".to_owned(),
            })
        );

        let mut perms = MapPermissionProvider::new();
        perms.set(id, "sunrise.kick", Tristate::True);

        assert_eq!(
            dispatcher.dispatch(&player, &perms, "/kick", &mut sink),
            Ok(CommandResult::Usage("/kick <player> [reason]".to_owned()))
        );
        assert_eq!(
            dispatcher.dispatch(&player, &perms, "/kick Alex", &mut sink),
            Ok(CommandResult::Ok(None))
        );
    }

    #[test]
    fn dispatch_checks_subcommand_permission_and_usage() {
        let mut dispatcher = CommandDispatcher::new();
        let spec = CommandSpec::new("warp")
            .permission("sunrise.warp")
            .subcommand(
                CommandSpec::new("set")
                    .permission("sunrise.warp.set")
                    .usage("/warp set <name>")
                    .arg(ArgSpec::required("name")),
            );

        dispatcher.register(spec, Box::new(|_ctx, _sink| CommandResult::Ok(None)));

        let (id, player) = test_player("Steve");
        let mut perms = MapPermissionProvider::new();
        perms.set(id, "sunrise.warp", Tristate::True);
        let mut sink = VecMessageSink::new();

        assert_eq!(
            dispatcher.dispatch(&player, &perms, "/warp set spawn", &mut sink),
            Err(SdkError::PermissionDenied {
                node: "sunrise.warp.set".to_owned(),
            })
        );

        perms.set(id, "sunrise.warp.set", Tristate::True);
        assert_eq!(
            dispatcher.dispatch(&player, &perms, "/warp set", &mut sink),
            Ok(CommandResult::Usage("/warp set <name>".to_owned()))
        );
        assert_eq!(
            dispatcher.dispatch(&player, &perms, "/warp set spawn", &mut sink),
            Ok(CommandResult::Ok(None))
        );
    }

    #[test]
    fn tab_complete_filters_commands_subcommands_and_arg_suggestions() {
        let mut dispatcher = CommandDispatcher::new();
        dispatcher.register(
            CommandSpec::new("gamemode")
                .alias("gm")
                .permission("sunrise.gamemode")
                .arg(ArgSpec::required("mode").with_suggestions([
                    "survival",
                    "creative",
                    "spectator",
                ]))
                .arg(ArgSpec::optional("player").with_suggestions(["Steve", "Alex"])),
            Box::new(|_ctx, _sink| CommandResult::Ok(None)),
        );
        dispatcher.register(
            CommandSpec::new("warp")
                .subcommand(
                    CommandSpec::new("set")
                        .permission("sunrise.warp.set")
                        .arg(ArgSpec::required("name").with_suggestions(["spawn", "shop"])),
                )
                .subcommand(CommandSpec::new("list")),
            Box::new(|_ctx, _sink| CommandResult::Ok(None)),
        );

        let (id, player) = test_player("Steve");
        let mut perms = MapPermissionProvider::new();

        assert_eq!(dispatcher.tab_complete(&player, &perms, "/"), vec!["warp"]);
        assert_eq!(
            dispatcher.tab_complete(&player, &perms, "/warp "),
            vec!["list"]
        );

        perms.set(id, "sunrise.gamemode", Tristate::True);
        perms.set(id, "sunrise.warp.set", Tristate::True);

        assert_eq!(
            dispatcher.tab_complete(&player, &perms, "/g"),
            vec!["gamemode", "gm"]
        );
        assert_eq!(
            dispatcher.tab_complete(&player, &perms, "/gm s"),
            vec!["spectator", "survival"]
        );
        assert_eq!(
            dispatcher.tab_complete(&player, &perms, "/gm survival "),
            vec!["Alex", "Steve"]
        );
        assert_eq!(
            dispatcher.tab_complete(&player, &perms, "/warp "),
            vec!["list", "set"]
        );
        assert_eq!(
            dispatcher.tab_complete(&player, &perms, "/warp set s"),
            vec!["shop", "spawn"]
        );
    }

    #[test]
    fn reregister_replaces_old_aliases() {
        let mut dispatcher = CommandDispatcher::new();
        dispatcher.register(
            CommandSpec::new("home").alias("h"),
            Box::new(|_ctx, _sink| CommandResult::Ok(Some("v1".to_owned()))),
        );
        dispatcher.register(
            CommandSpec::new("home").alias("hm"),
            Box::new(|_ctx, _sink| CommandResult::Ok(Some("v2".to_owned()))),
        );

        let mut sink = VecMessageSink::new();
        assert_eq!(
            dispatcher.dispatch(&CommandActor::console(), &AllowAll, "/h", &mut sink),
            Err(SdkError::CommandNotFound("h".to_owned()))
        );
        assert_eq!(
            dispatcher.dispatch(&CommandActor::console(), &AllowAll, "/hm", &mut sink),
            Ok(CommandResult::Ok(Some("v2".to_owned())))
        );
    }
}
