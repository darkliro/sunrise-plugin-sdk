use std::collections::HashMap;
use std::fmt;

use crate::actor::{CommandActor, MessageSink};
use crate::brigadier::{ArgumentType, parse_arg};
use crate::error::{SdkError, SdkResult};
use crate::permission::PermissionProvider;
use crate::plugin::CommandResult;
use crate::server::ServerContext;

#[derive(Clone, Debug, PartialEq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct ArgSpec {
    pub name: String,
    pub required: bool,
    pub suggestions: Vec<String>,
    pub arg_type: Option<ArgumentType>,
}

impl ArgSpec {
    #[must_use]
    pub fn new(name: impl Into<String>, required: bool) -> Self {
        Self {
            name: name.into(),
            required,
            suggestions: Vec::new(),
            arg_type: None,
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

    #[must_use]
    pub fn with_type(mut self, arg_type: ArgumentType) -> Self {
        self.arg_type = Some(arg_type);
        self
    }
}

#[derive(Clone, Debug, PartialEq)]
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

pub type CommandHandler = Box<
    dyn Fn(&CommandContext<'_>, &mut dyn ServerContext, &mut dyn MessageSink) -> CommandResult
        + Send
        + Sync,
>;

pub type TabCompleter =
    Box<dyn Fn(&CommandContext<'_>, &dyn ServerContext, usize, &str) -> Vec<String> + Send + Sync>;

struct RegisteredCommand {
    spec: CommandSpec,
    handler: CommandHandler,
    completer: Option<TabCompleter>,
}

/// Unforgeable registration owner; only [`PluginContext`](crate::manager::PluginContext) and the
/// crate-internal host surface mint one.
///
/// ```compile_fail
/// use sunrise_plugin_sdk::prelude::*;
///
/// let owner = CommandOwner::new("rogue");
/// ```
///
/// The host owner has no public constructor either; hosts register through
/// [`CommandHost`](crate::server::CommandHost).
///
/// ```compile_fail
/// use sunrise_plugin_sdk::prelude::*;
///
/// let owner = CommandOwner::host();
/// ```
pub struct CommandOwner<'a> {
    plugin: &'a str,
}

impl<'a> CommandOwner<'a> {
    pub(crate) const fn new(plugin: &'a str) -> Self {
        Self { plugin }
    }

    pub(crate) const fn host() -> Self {
        Self::new(crate::server::HOST_OWNER)
    }

    pub(crate) const fn plugin(&self) -> &'a str {
        self.plugin
    }
}

/// Registry of plugin commands; plugins register through [`PluginContext`](crate::manager::PluginContext)
/// only, and hosts through [`CommandHost`](crate::server::CommandHost). Every entry point below
/// needs a [`CommandOwner`] token, which plugins and downstream crates cannot mint.
///
/// ```compile_fail
/// use sunrise_plugin_sdk::prelude::*;
///
/// let mut dispatcher = CommandDispatcher::new();
/// let handler: CommandHandler = Box::new(|_ctx, _server, _sink| CommandResult::Ok(None));
/// dispatcher.register(CommandSpec::new("pay"), handler);
/// ```
///
/// ```compile_fail
/// use sunrise_plugin_sdk::prelude::*;
///
/// let mut dispatcher = CommandDispatcher::new();
/// let handler: CommandHandler = Box::new(|_ctx, _server, _sink| CommandResult::Ok(None));
/// dispatcher.register(CommandOwner::host(), CommandSpec::new("pay"), handler);
/// ```
///
/// ```compile_fail
/// use sunrise_plugin_sdk::prelude::*;
///
/// let mut dispatcher = CommandDispatcher::new();
/// dispatcher.unregister_plugin("economy");
/// ```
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

    /// Registers `spec` for `owner`. Public but token-bound: [`CommandOwner`] is minted only
    /// inside this crate, so plugins reach registration through
    /// [`PluginContext`](crate::manager::PluginContext) and hosts through
    /// [`CommandHost::register_host_command`](crate::server::CommandHost::register_host_command).
    pub fn register(
        &mut self,
        owner: CommandOwner<'_>,
        spec: CommandSpec,
        handler: CommandHandler,
    ) -> SdkResult<()> {
        self.insert_for(owner.plugin().to_owned(), spec, handler, None)
    }

    /// Token-bound registration with a tab completer; see [`Self::register`].
    pub fn register_with_completer(
        &mut self,
        owner: CommandOwner<'_>,
        spec: CommandSpec,
        handler: CommandHandler,
        completer: TabCompleter,
    ) -> SdkResult<()> {
        self.insert_for(owner.plugin().to_owned(), spec, handler, Some(completer))
    }

    #[cfg(test)]
    fn register_unowned(&mut self, spec: CommandSpec, handler: CommandHandler) {
        self.insert(None, spec, handler, None);
    }

    #[cfg(test)]
    fn register_unowned_with_completer(
        &mut self,
        spec: CommandSpec,
        handler: CommandHandler,
        completer: TabCompleter,
    ) {
        self.insert(None, spec, handler, Some(completer));
    }

    pub(crate) fn register_for(
        &mut self,
        plugin: impl Into<String>,
        spec: CommandSpec,
        handler: CommandHandler,
    ) -> SdkResult<()> {
        self.insert_for(plugin.into(), spec, handler, None)
    }

    pub(crate) fn register_for_with_completer(
        &mut self,
        plugin: impl Into<String>,
        spec: CommandSpec,
        handler: CommandHandler,
        completer: TabCompleter,
    ) -> SdkResult<()> {
        self.insert_for(plugin.into(), spec, handler, Some(completer))
    }

    /// Removes every command owned by `plugin`; crate-internal so plugins cannot unregister
    /// another owner's commands.
    pub(crate) fn unregister_plugin(&mut self, plugin: &str) -> usize {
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

    fn insert_for(
        &mut self,
        owner: String,
        spec: CommandSpec,
        handler: CommandHandler,
        completer: Option<TabCompleter>,
    ) -> SdkResult<()> {
        validate_arg_layout(&spec)?;
        self.ensure_available(&spec, &owner)?;
        self.insert(Some(owner), spec, handler, completer);
        Ok(())
    }

    fn ensure_available(&self, spec: &CommandSpec, owner: &str) -> SdkResult<()> {
        let primary = spec.name.to_ascii_lowercase();
        if let Some(existing) = self.owners.get(&primary)
            && existing != owner
        {
            return Err(SdkError::PluginError(format!(
                "command '{primary}' is already owned by plugin '{existing}'"
            )));
        }
        for alias in &spec.aliases {
            self.ensure_name_available(&alias.to_ascii_lowercase(), owner)?;
        }
        Ok(())
    }

    fn ensure_name_available(&self, key: &str, owner: &str) -> SdkResult<()> {
        if let Some(existing) = self.owner_of(key)
            && existing != owner
        {
            return Err(SdkError::PluginError(format!(
                "command '{key}' is already owned by plugin '{existing}'"
            )));
        }
        Ok(())
    }

    fn owner_of(&self, key: &str) -> Option<&str> {
        if let Some(owner) = self.owners.get(key) {
            return Some(owner.as_str());
        }
        let primary = self.aliases.get(key)?;
        self.owners.get(primary).map(String::as_str)
    }

    fn insert(
        &mut self,
        owner: Option<String>,
        spec: CommandSpec,
        handler: CommandHandler,
        completer: Option<TabCompleter>,
    ) {
        let primary = spec.name.to_ascii_lowercase();
        self.reclaim_alias(&primary);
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
        self.commands.insert(
            primary,
            RegisteredCommand {
                spec,
                handler,
                completer,
            },
        );
    }

    /// A primary name always wins over another plugin's secondary alias.
    fn reclaim_alias(&mut self, key: &str) {
        if let Some(other) = self.aliases.remove(key)
            && let Some(command) = self.commands.get_mut(&other)
        {
            command
                .spec
                .aliases
                .retain(|alias| alias.to_ascii_lowercase() != key);
        }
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
        server: &mut dyn ServerContext,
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

        match validate_spec_chain(&entry.spec, args, actor, server.permissions()) {
            Ok(Some(usage)) => return Ok(CommandResult::Usage(usage)),
            Ok(None) => {}
            Err(err) => {
                sink.send_message(&denial_message(&err));
                return Err(err);
            }
        }

        let ctx = CommandContext {
            actor,
            label: label.as_str(),
            args,
        };
        Ok((entry.handler)(&ctx, server, sink))
    }

    #[must_use]
    pub fn tab_complete(
        &self,
        actor: &CommandActor,
        server: &dyn ServerContext,
        partial_line: &str,
    ) -> Vec<String> {
        let perms = server.permissions();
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
            if let Some(arg_type) = &arg_spec.arg_type {
                for suggestion in type_suggestions(arg_type) {
                    if suggestion.starts_with(&current_prefix) {
                        results.push((*suggestion).to_owned());
                    }
                }
            }
        }

        if let Some(completer) = &entry.completer {
            let ctx = CommandContext {
                actor,
                label: label.as_str(),
                args: completed_args,
            };
            results.extend((completer)(&ctx, server, arg_index, &current_prefix));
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

fn validate_arg_layout(spec: &CommandSpec) -> SdkResult<()> {
    let mut first_optional = None;
    for arg in &spec.args {
        if arg.required {
            if let Some(optional) = first_optional {
                return Err(SdkError::PluginError(format!(
                    "optional argument '{optional}' must follow all required arguments"
                )));
            }
        } else if first_optional.is_none() {
            first_optional = Some(arg.name.as_str());
        }
    }
    for sub in &spec.subcommands {
        validate_arg_layout(sub)?;
    }
    Ok(())
}

fn validate_spec_chain(
    spec: &CommandSpec,
    args: &[String],
    actor: &CommandActor,
    perms: &dyn PermissionProvider,
) -> SdkResult<Option<String>> {
    if let Some(perm) = spec.permission.as_deref() {
        actor.require_permission(perms, perm)?;
    }

    if let Some((first, rest)) = args.split_first()
        && let Some(sub) = spec.find_subcommand(&first.to_ascii_lowercase())
    {
        return validate_spec_chain(sub, rest, actor, perms);
    }

    if args.len() < spec.min_required_args() {
        return Ok(Some(spec.usage_or_default()));
    }
    let consumed = validate_arg_types(spec, args)?;
    let last_is_greedy = spec
        .args
        .last()
        .and_then(|arg| arg.arg_type.as_ref())
        .is_some_and(|arg_type| matches!(arg_type, ArgumentType::GreedyString));
    if consumed < args.len() && !last_is_greedy {
        return Err(SdkError::InvalidArgument("too many arguments".to_owned()));
    }
    Ok(None)
}

fn validate_arg_types(spec: &CommandSpec, args: &[String]) -> SdkResult<usize> {
    let mut index = 0;
    for arg in &spec.args {
        if index >= args.len() {
            break;
        }
        let Some(arg_type) = arg.arg_type.as_ref() else {
            index += 1;
            continue;
        };
        match arg_type {
            ArgumentType::BlockPosition => {
                let Some(tokens) = args.get(index..index + 3) else {
                    return Err(SdkError::InvalidArgument(format!(
                        "argument '{}': expected three coordinates",
                        arg.name
                    )));
                };
                parse_typed_arg(arg_type, arg, &tokens.join(" "))?;
                index += 3;
            }
            ArgumentType::GreedyString => {
                parse_typed_arg(arg_type, arg, &args[index..].join(" "))?;
                return Ok(args.len());
            }
            ArgumentType::QuotedString => {
                let escaped = args[index].replace('\\', "\\\\").replace('"', "\\\"");
                parse_typed_arg(arg_type, arg, &format!("\"{escaped}\""))?;
                index += 1;
            }
            _ => {
                parse_typed_arg(arg_type, arg, &args[index])?;
                index += 1;
            }
        }
    }
    Ok(index)
}

fn parse_typed_arg(arg_type: &ArgumentType, arg: &ArgSpec, input: &str) -> SdkResult<()> {
    match parse_arg(arg_type, input, 0) {
        Ok((_, end)) if end == input.len() => Ok(()),
        Ok(_) => Err(SdkError::InvalidArgument(format!(
            "argument '{}': unexpected trailing input",
            arg.name
        ))),
        Err(err) => Err(SdkError::InvalidArgument(format!(
            "argument '{}': {}",
            arg.name, err.message
        ))),
    }
}

fn denial_message(err: &SdkError) -> String {
    match err {
        SdkError::PermissionDenied { node } => {
            format!("You do not have permission to run this command (requires '{node}').")
        }
        other => other.to_string(),
    }
}

fn type_suggestions(arg_type: &ArgumentType) -> &'static [&'static str] {
    match arg_type {
        ArgumentType::Bool => &["false", "true"],
        ArgumentType::EntitySelector => &["@a", "@e", "@p", "@r", "@s"],
        ArgumentType::GameMode => &["adventure", "creative", "spectator", "survival"],
        _ => &[],
    }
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
    use crate::identity::{PlayerId, PlayerRef, WorldId};
    use crate::live_host::LiveServerHost;
    use crate::permission::{AllowAll, DenyAll, MapPermissionProvider, Tristate};
    use crate::player::MockPlayer;
    use crate::spatial::Location;

    fn test_player(name: &str) -> (PlayerId, CommandActor) {
        let id = PlayerId::from_bytes([42; 16]);
        let actor = CommandActor::player(PlayerRef::new(id, name), None);
        (id, actor)
    }

    fn test_server(perms: impl PermissionProvider + 'static) -> LiveServerHost {
        let mut server = LiveServerHost::new();
        server.server_mut().set_permission_provider(Box::new(perms));
        server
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
            .arg(ArgSpec::optional("target").with_type(ArgumentType::Word))
            .subcommand(CommandSpec::new("here").permission("sunrise.tp.here"));

        assert_eq!(spec.name, "teleport");
        assert_eq!(spec.aliases, vec!["tp", "tpo"]);
        assert_eq!(spec.permission.as_deref(), Some("sunrise.tp"));
        assert_eq!(spec.usage, "/tp <player> [target]");
        assert_eq!(spec.description, "Teleport to a player");
        assert_eq!(spec.args.len(), 2);
        assert!(spec.args[0].required);
        assert_eq!(spec.args[0].suggestions, vec!["Steve", "Alex"]);
        assert_eq!(spec.args[0].arg_type, None);
        assert!(!spec.args[1].required);
        assert_eq!(spec.args[1].arg_type, Some(ArgumentType::Word));
        assert_eq!(spec.subcommands.len(), 1);
    }

    #[test]
    fn dispatch_strips_slash_resolves_alias_and_passes_quoted_args() {
        let mut dispatcher = CommandDispatcher::new();
        let spec = CommandSpec::new("broadcast")
            .alias("bc")
            .usage("/bc <message> <source>")
            .arg(ArgSpec::required("message"))
            .arg(ArgSpec::required("source"));

        dispatcher.register_unowned(
            spec,
            Box::new(|ctx, _server, sink| {
                sink.send_message(&format!("{}:{}", ctx.label, ctx.args.join("|")));
                CommandResult::Ok(Some("sent".to_owned()))
            }),
        );

        let mut sink = VecMessageSink::new();
        let mut server = LiveServerHost::new();
        let res = dispatcher.dispatch(
            &CommandActor::console(),
            &mut server,
            r#"  /BC "hello world" 'from sunrise'  "#,
            &mut sink,
        );

        assert_eq!(res, Ok(CommandResult::Ok(Some("sent".to_owned()))));
        assert_eq!(sink.messages(), &["BC:hello world|from sunrise"]);
    }

    #[test]
    fn dispatch_unknown_and_empty_return_command_not_found() {
        let dispatcher = CommandDispatcher::new();
        let mut server = LiveServerHost::new();
        let mut sink = VecMessageSink::new();

        assert_eq!(
            dispatcher.dispatch(&CommandActor::console(), &mut server, "   ", &mut sink),
            Err(SdkError::CommandNotFound(String::new()))
        );
        assert_eq!(
            dispatcher.dispatch(&CommandActor::console(), &mut server, "/nope", &mut sink),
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

        dispatcher.register_unowned(
            spec,
            Box::new(|_ctx, _server, _sink| CommandResult::Ok(None)),
        );

        let (id, player) = test_player("Steve");
        let mut sink = VecMessageSink::new();
        let mut denied_server = test_server(DenyAll);

        assert_eq!(
            dispatcher.dispatch(&player, &mut denied_server, "/kick Alex", &mut sink),
            Err(SdkError::PermissionDenied {
                node: "sunrise.kick".to_owned(),
            })
        );
        assert_eq!(
            sink.messages(),
            &["You do not have permission to run this command (requires 'sunrise.kick')."]
        );

        let mut perms = MapPermissionProvider::new();
        perms.set(id, "sunrise.kick", Tristate::True);
        let mut server = test_server(perms);

        assert_eq!(
            dispatcher.dispatch(&player, &mut server, "/kick", &mut sink),
            Ok(CommandResult::Usage("/kick <player> [reason]".to_owned()))
        );
        assert_eq!(
            dispatcher.dispatch(&player, &mut server, "/kick Alex", &mut sink),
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

        dispatcher.register_unowned(
            spec,
            Box::new(|_ctx, _server, _sink| CommandResult::Ok(None)),
        );

        let (id, player) = test_player("Steve");
        let mut perms = MapPermissionProvider::new();
        perms.set(id, "sunrise.warp", Tristate::True);
        let mut server = test_server(perms);
        let mut sink = VecMessageSink::new();

        assert_eq!(
            dispatcher.dispatch(&player, &mut server, "/warp set spawn", &mut sink),
            Err(SdkError::PermissionDenied {
                node: "sunrise.warp.set".to_owned(),
            })
        );

        let mut perms = MapPermissionProvider::new();
        perms.set(id, "sunrise.warp", Tristate::True);
        perms.set(id, "sunrise.warp.set", Tristate::True);
        let mut server = test_server(perms);

        assert_eq!(
            dispatcher.dispatch(&player, &mut server, "/warp set", &mut sink),
            Ok(CommandResult::Usage("/warp set <name>".to_owned()))
        );
        assert_eq!(
            dispatcher.dispatch(&player, &mut server, "/warp set spawn", &mut sink),
            Ok(CommandResult::Ok(None))
        );
    }

    #[test]
    fn tab_complete_filters_commands_subcommands_and_arg_suggestions() {
        let mut dispatcher = CommandDispatcher::new();
        dispatcher.register_unowned(
            CommandSpec::new("gamemode")
                .alias("gm")
                .permission("sunrise.gamemode")
                .arg(ArgSpec::required("mode").with_suggestions([
                    "survival",
                    "creative",
                    "spectator",
                ]))
                .arg(ArgSpec::optional("player").with_suggestions(["Steve", "Alex"])),
            Box::new(|_ctx, _server, _sink| CommandResult::Ok(None)),
        );
        dispatcher.register_unowned(
            CommandSpec::new("warp")
                .subcommand(
                    CommandSpec::new("set")
                        .permission("sunrise.warp.set")
                        .arg(ArgSpec::required("name").with_suggestions(["spawn", "shop"])),
                )
                .subcommand(CommandSpec::new("list")),
            Box::new(|_ctx, _server, _sink| CommandResult::Ok(None)),
        );

        let (id, player) = test_player("Steve");
        let denied = test_server(MapPermissionProvider::new());

        assert_eq!(dispatcher.tab_complete(&player, &denied, "/"), vec!["warp"]);
        assert_eq!(
            dispatcher.tab_complete(&player, &denied, "/warp "),
            vec!["list"]
        );

        let mut perms = MapPermissionProvider::new();
        perms.set(id, "sunrise.gamemode", Tristate::True);
        perms.set(id, "sunrise.warp.set", Tristate::True);
        let server = test_server(perms);

        assert_eq!(
            dispatcher.tab_complete(&player, &server, "/g"),
            vec!["gamemode", "gm"]
        );
        assert_eq!(
            dispatcher.tab_complete(&player, &server, "/gm s"),
            vec!["spectator", "survival"]
        );
        assert_eq!(
            dispatcher.tab_complete(&player, &server, "/gm survival "),
            vec!["Alex", "Steve"]
        );
        assert_eq!(
            dispatcher.tab_complete(&player, &server, "/warp "),
            vec!["list", "set"]
        );
        assert_eq!(
            dispatcher.tab_complete(&player, &server, "/warp set s"),
            vec!["shop", "spawn"]
        );
    }

    #[test]
    fn reregister_replaces_old_aliases() {
        let mut dispatcher = CommandDispatcher::new();
        dispatcher.register_unowned(
            CommandSpec::new("home").alias("h"),
            Box::new(|_ctx, _server, _sink| CommandResult::Ok(Some("v1".to_owned()))),
        );
        dispatcher.register_unowned(
            CommandSpec::new("home").alias("hm"),
            Box::new(|_ctx, _server, _sink| CommandResult::Ok(Some("v2".to_owned()))),
        );

        let mut server = LiveServerHost::new();
        let mut sink = VecMessageSink::new();
        assert_eq!(
            dispatcher.dispatch(&CommandActor::console(), &mut server, "/h", &mut sink),
            Err(SdkError::CommandNotFound("h".to_owned()))
        );
        assert_eq!(
            dispatcher.dispatch(&CommandActor::console(), &mut server, "/hm", &mut sink),
            Ok(CommandResult::Ok(Some("v2".to_owned())))
        );
    }

    #[test]
    fn dispatch_hands_server_context_to_handlers() -> SdkResult<()> {
        let mut dispatcher = CommandDispatcher::new();
        dispatcher.register_unowned(
            CommandSpec::new("who").permission("sunrise.who"),
            Box::new(|_ctx, server, sink| {
                let online = server.online_player_ids().len();
                sink.send_message(&format!("{online} online"));
                CommandResult::Ok(Some(online.to_string()))
            }),
        );

        let (id, player) = test_player("Steve");
        let world = WorldId::new("world")?;
        let mut server = test_server(AllowAll);
        server.server_mut().add_player(MockPlayer::new(
            id,
            "Steve",
            Location::at(world, 0.0, 64.0, 0.0),
        ));

        let mut sink = VecMessageSink::new();
        assert_eq!(
            dispatcher.dispatch(&player, &mut server, "/who", &mut sink),
            Ok(CommandResult::Ok(Some("1".to_owned())))
        );
        assert_eq!(sink.messages(), &["1 online"]);
        Ok(())
    }

    #[test]
    fn tab_complete_uses_context_aware_completer() -> SdkResult<()> {
        let mut dispatcher = CommandDispatcher::new();
        dispatcher.register_unowned_with_completer(
            CommandSpec::new("msg").arg(ArgSpec::required("player")),
            Box::new(|_ctx, _server, _sink| CommandResult::Ok(None)),
            Box::new(|ctx, server, arg_index, prefix| {
                let prefix = prefix.to_ascii_lowercase();
                server
                    .online_players()
                    .into_iter()
                    .map(|player| player.name)
                    .filter(|name| {
                        ctx.actor.name() == "Admin"
                            && arg_index == 0
                            && name.to_ascii_lowercase().starts_with(&prefix)
                    })
                    .collect()
            }),
        );

        let world = WorldId::new("world")?;
        let mut server = LiveServerHost::new();
        server.server_mut().add_player(MockPlayer::new(
            PlayerId::from_bytes([1; 16]),
            "Alice",
            Location::at(world.clone(), 0.0, 64.0, 0.0),
        ));
        server.server_mut().add_player(MockPlayer::new(
            PlayerId::from_bytes([2; 16]),
            "Bob",
            Location::at(world, 0.0, 64.0, 0.0),
        ));

        let actor =
            CommandActor::player(PlayerRef::new(PlayerId::from_bytes([3; 16]), "Admin"), None);
        assert_eq!(
            dispatcher.tab_complete(&actor, &server, "/msg A"),
            vec!["Alice"]
        );
        assert_eq!(
            dispatcher.tab_complete(&actor, &server, "/msg "),
            vec!["Alice", "Bob"]
        );
        Ok(())
    }

    #[test]
    fn tab_complete_uses_argument_types() {
        let mut dispatcher = CommandDispatcher::new();
        dispatcher.register_unowned(
            CommandSpec::new("gamemode")
                .arg(ArgSpec::required("mode").with_type(ArgumentType::GameMode)),
            Box::new(|_ctx, _server, _sink| CommandResult::Ok(None)),
        );

        let server = LiveServerHost::new();
        assert_eq!(
            dispatcher.tab_complete(&CommandActor::console(), &server, "/gamemode "),
            vec!["adventure", "creative", "spectator", "survival"]
        );
    }

    #[test]
    fn unregister_plugin_removes_owned_commands_and_aliases() {
        let mut dispatcher = CommandDispatcher::new();
        assert!(
            dispatcher
                .register_for(
                    "shop",
                    CommandSpec::new("shop").alias("s"),
                    Box::new(|_ctx, _server, _sink| CommandResult::Ok(None)),
                )
                .is_ok()
        );
        assert!(
            dispatcher
                .register_for(
                    "shop",
                    CommandSpec::new("balance"),
                    Box::new(|_ctx, _server, _sink| CommandResult::Ok(None)),
                )
                .is_ok()
        );
        assert!(
            dispatcher
                .register_for(
                    "core",
                    CommandSpec::new("spawn"),
                    Box::new(|_ctx, _server, _sink| CommandResult::Ok(None)),
                )
                .is_ok()
        );
        assert_eq!(dispatcher.command_count(), 3);
        assert_eq!(dispatcher.unregister_plugin("shop"), 2);
        assert_eq!(dispatcher.command_count(), 1);

        let mut server = LiveServerHost::new();
        let mut sink = VecMessageSink::new();
        assert_eq!(
            dispatcher.dispatch(&CommandActor::console(), &mut server, "/s", &mut sink),
            Err(SdkError::CommandNotFound("s".to_owned()))
        );
        assert_eq!(
            dispatcher.dispatch(&CommandActor::console(), &mut server, "/spawn", &mut sink),
            Ok(CommandResult::Ok(None))
        );
    }
}
