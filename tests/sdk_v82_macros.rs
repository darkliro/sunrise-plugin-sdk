#![cfg(feature = "macros")]
#![deny(clippy::unwrap_used, clippy::expect_used)]

use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};

use sunrise_plugin_sdk::actor::{CommandActor, MessageSink, VecMessageSink};
use sunrise_plugin_sdk::command::CommandContext;
use sunrise_plugin_sdk::error::{SdkError, SdkResult};
use sunrise_plugin_sdk::event::{Cancellable, dispatch_event};
use sunrise_plugin_sdk::live_host::LiveServerHost;
use sunrise_plugin_sdk::manager::Plugin;
use sunrise_plugin_sdk::plugin::ApiVersion;
use sunrise_plugin_sdk::prelude::*;
use sunrise_plugin_sdk::server::ServerContext;

struct State {
    hits: AtomicUsize,
}

impl Default for State {
    fn default() -> Self {
        Self {
            hits: AtomicUsize::new(0),
        }
    }
}

#[plugin(
    name = "macro-demo",
    version = "0.3.0",
    authors = ["Arthur", "Sunrise"],
    soft_depends = ["vault"],
    depends = ["core"],
    api_version = (8, 0),
    threading = concurrent
)]
struct MacroPlugin {
    state: Arc<State>,
}

#[plugin(name = "core", version = "1.0.0")]
struct CorePlugin;

#[service(
    id = "macro-economy",
    version = "1.2.0",
    description = "Macro economy API",
    required = false
)]
struct MacroService;

struct VetoEvent {
    cancelled: bool,
    value: usize,
}

impl Cancellable for VetoEvent {
    fn is_cancelled(&self) -> bool {
        self.cancelled
    }

    fn set_cancelled(&mut self, cancelled: bool) {
        self.cancelled = cancelled;
    }
}

#[listener(priority = high, ignore_cancelled)]
fn on_veto(state: Arc<State>, event: &mut VetoEvent) {
    state.hits.fetch_add(event.value, Ordering::SeqCst);
}

#[listener]
fn on_veto_observe(state: Arc<State>, event: &VetoEvent, server: &mut dyn ServerContext) {
    let _ = server;
    state.hits.fetch_add(event.value * 10, Ordering::SeqCst);
}

#[command(
    "pay",
    permission = "macro.economy.pay",
    description = "Pay a player",
    usage = "/pay <target> [amount]",
    aliases = ["p"],
    args = ["target:word", "amount?:int(1..64)", "loud?:bool"]
)]
fn pay_cmd(
    state: Arc<State>,
    ctx: &CommandContext<'_>,
    _server: &mut dyn ServerContext,
    _sink: &mut dyn MessageSink,
) -> CommandResult {
    state.hits.fetch_add(1, Ordering::SeqCst);
    match pay_cmd_extract(ctx) {
        Ok(args) => CommandResult::Ok(Some(format!(
            "{}:{:?}:{:?}",
            args.target, args.amount, args.loud
        ))),
        Err(error) => CommandResult::Error(error.to_string()),
    }
}

#[test]
fn plugin_macro_generates_meta_and_depends() -> SdkResult<()> {
    let plugin = MacroPlugin {
        state: Arc::new(State::default()),
    };
    let meta = Plugin::meta(&plugin);
    assert_eq!(meta.name, "macro-demo");
    assert_eq!(meta.version, "0.3.0");
    assert_eq!(
        meta.authors,
        vec!["Arthur".to_owned(), "Sunrise".to_owned()]
    );
    assert_eq!(meta.soft_depends, vec!["vault".to_owned()]);
    assert_eq!(meta.api_version, Some(ApiVersion::new(8, 0)));
    assert_eq!(
        meta.threading,
        sunrise_plugin_sdk::plugin::ThreadingMode::Concurrent
    );
    assert_eq!(Plugin::depends(&plugin), &["core".to_owned()]);
    assert_eq!(MacroPlugin::plugin_meta(), *meta);
    assert_eq!(Arc::strong_count(&plugin.state), 1);
    Ok(())
}

#[test]
fn listener_macro_registers_typed_handlers_with_explicit_arc() -> SdkResult<()> {
    let state = Arc::new(State::default());
    let mut host = LiveServerHost::new();
    {
        let mut ctx = host.plugin_context("macro-demo");
        let _ = register_on_veto(&mut ctx, Arc::clone(&state));
        let _ = register_on_veto_observe(&mut ctx, Arc::clone(&state));
    }

    let mut skipped = VetoEvent {
        cancelled: true,
        value: 2,
    };
    dispatch_event(&mut host, &mut skipped)?;
    assert_eq!(state.hits.load(Ordering::SeqCst), 20);

    let mut active = VetoEvent {
        cancelled: false,
        value: 3,
    };
    dispatch_event(&mut host, &mut active)?;
    assert_eq!(state.hits.load(Ordering::SeqCst), 53);
    Ok(())
}

#[test]
fn command_macro_generates_spec_extractor_and_registration() -> SdkResult<()> {
    let spec = pay_cmd_spec();
    assert_eq!(spec.name, "pay");
    assert_eq!(spec.permission.as_deref(), Some("macro.economy.pay"));
    assert_eq!(spec.description, "Pay a player");
    assert_eq!(spec.usage, "/pay <target> [amount]");
    assert_eq!(spec.aliases, vec!["p".to_owned()]);
    assert_eq!(spec.args.len(), 3);
    assert_eq!(spec.args[0].name, "target");
    assert!(spec.args[0].required);
    assert_eq!(spec.args[1].name, "amount");
    assert!(!spec.args[1].required);
    assert_eq!(spec.args[2].name, "loud");
    assert!(!spec.args[2].required);

    let state = Arc::new(State::default());
    let mut host = LiveServerHost::new();
    {
        let mut ctx = host.plugin_context("macro-demo");
        register_pay_cmd(&mut ctx, Arc::clone(&state))?;
    }
    let dispatcher = std::mem::take(host.commands_mut());
    let mut server = LiveServerHost::new();
    let mut sink = VecMessageSink::new();
    let actor = CommandActor::console();

    assert_eq!(
        dispatcher.dispatch(&actor, &mut server, "/pay alice 5 true", &mut sink)?,
        CommandResult::Ok(Some("alice:Some(5):Some(true)".to_owned()))
    );
    assert_eq!(
        dispatcher.dispatch(&actor, &mut server, "/p bob", &mut sink)?,
        CommandResult::Ok(Some("bob:None:None".to_owned()))
    );
    assert_eq!(state.hits.load(Ordering::SeqCst), 2);
    Ok(())
}

#[test]
fn command_extract_reports_missing_required_argument() {
    let state = Arc::new(State::default());
    let mut host = LiveServerHost::new();
    {
        let mut ctx = host.plugin_context("macro-demo");
        let _ = register_pay_cmd(&mut ctx, Arc::clone(&state));
    }
    let dispatcher = std::mem::take(host.commands_mut());
    let mut server = LiveServerHost::new();
    let mut sink = VecMessageSink::new();
    let result = dispatcher.dispatch(
        &CommandActor::console(),
        &mut server,
        "/pay alice 999",
        &mut sink,
    );
    assert!(matches!(result, Err(SdkError::InvalidArgument(_))));
}

#[test]
fn service_macro_generates_contract_descriptor() {
    assert_eq!(MacroService::SERVICE_ID, "macro-economy");
    assert_eq!(MacroService::SERVICE_VERSION, "1.2.0");
    let contract = MacroService::service_contract("macro-demo");
    assert_eq!(contract.name, "macro-economy");
    assert_eq!(contract.provider, "macro-demo");
    assert_eq!(contract.api_version, Some(ApiVersion::new(1, 2)));
    assert_eq!(contract.description.as_deref(), Some("Macro economy API"));
    assert!(!contract.required);
}

#[test]
fn macros_work_through_registered_plugin_lifecycle() -> SdkResult<()> {
    let state = Arc::new(State::default());
    let mut manager = sunrise_plugin_sdk::manager::PluginManager::new();
    manager.register(Box::new(CorePlugin))?;
    manager.register(Box::new(MacroPlugin {
        state: Arc::clone(&state),
    }))?;
    let enabled = manager.enable_all(&mut LiveServerHost::new())?;
    assert_eq!(enabled, vec!["core".to_owned(), "macro-demo".to_owned()]);
    Ok(())
}
