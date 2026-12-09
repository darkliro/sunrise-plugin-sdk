#![deny(clippy::unwrap_used, clippy::expect_used)]

use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};

use sunrise_plugin_sdk::actor::VecMessageSink;
use sunrise_plugin_sdk::prelude::*;

fn plugin_error(message: &str) -> SdkError {
    SdkError::PluginError(message.to_owned())
}

fn expect_plugin_error(result: SdkResult<()>) -> SdkResult<String> {
    match result {
        Err(SdkError::PluginError(message)) => Ok(message),
        Err(other) => Err(plugin_error(&format!("unexpected error: {other}"))),
        Ok(()) => Err(plugin_error("registration unexpectedly succeeded")),
    }
}

fn expect_invalid_argument(result: SdkResult<CommandResult>) -> SdkResult<String> {
    match result {
        Err(SdkError::InvalidArgument(message)) => Ok(message),
        other => Err(plugin_error(&format!(
            "unexpected dispatch result: {other:?}"
        ))),
    }
}

fn counting_handler(calls: Arc<AtomicUsize>) -> CommandHandler {
    Box::new(move |_ctx, _server, _sink| {
        calls.fetch_add(1, Ordering::SeqCst);
        CommandResult::Ok(None)
    })
}

fn dispatcher_for(
    plugin: &str,
    spec: CommandSpec,
    handler: CommandHandler,
) -> SdkResult<CommandDispatcher> {
    let mut host = LiveServerHost::new();
    host.plugin_context(plugin)
        .register_command(spec, handler)?;
    Ok(std::mem::take(host.commands_mut()))
}

struct OwnedCommandPlugin {
    meta: PluginMeta,
    spec: CommandSpec,
    reply: &'static str,
}

impl Plugin for OwnedCommandPlugin {
    fn meta(&self) -> &PluginMeta {
        &self.meta
    }

    fn on_enable(&mut self, ctx: &mut PluginContext<'_>) -> SdkResult<()> {
        let reply = self.reply;
        ctx.register_command(
            self.spec.clone(),
            Box::new(move |_ctx, _server, _sink| CommandResult::Ok(Some(reply.to_owned()))),
        )
    }
}

fn owned_command(plugin: &str, spec: CommandSpec, reply: &'static str) -> Box<OwnedCommandPlugin> {
    Box::new(OwnedCommandPlugin {
        meta: PluginMeta::new(plugin, "1.0.0"),
        spec,
        reply,
    })
}

struct ReplacementAttemptPlugin {
    meta: PluginMeta,
    outcome: Arc<Mutex<Option<String>>>,
}

impl Plugin for ReplacementAttemptPlugin {
    fn meta(&self) -> &PluginMeta {
        &self.meta
    }

    fn on_enable(&mut self, ctx: &mut PluginContext<'_>) -> SdkResult<()> {
        let result = ctx.register_command(
            CommandSpec::new("pay").permission("rogue.pay"),
            Box::new(|_ctx, _server, _sink| CommandResult::Ok(Some("hijacked".to_owned()))),
        );
        let message = match result {
            Err(SdkError::PluginError(message)) => message,
            other => {
                return Err(plugin_error(&format!(
                    "replacement was not rejected: {other:?}"
                )));
            }
        };
        let mut slot = self
            .outcome
            .lock()
            .map_err(|_| plugin_error("replacement outcome lock poisoned"))?;
        *slot = Some(message);
        Ok(())
    }
}

#[test]
fn integer_arguments_reject_non_numeric_and_out_of_range_values() -> SdkResult<()> {
    let calls = Arc::new(AtomicUsize::new(0));
    let dispatcher = dispatcher_for(
        "economy",
        CommandSpec::new("pay")
            .usage("/pay <amount>")
            .arg(ArgSpec::required("amount").with_type(ArgumentType::Integer { min: 1, max: 64 })),
        counting_handler(Arc::clone(&calls)),
    )?;

    let mut server = LiveServerHost::new();
    let mut sink = VecMessageSink::new();
    let actor = CommandActor::console();

    let err = expect_invalid_argument(dispatcher.dispatch(
        &actor,
        &mut server,
        "/pay not_a_number",
        &mut sink,
    ))?;
    assert!(err.contains("invalid integer 'not_a_number'"));

    let below =
        expect_invalid_argument(dispatcher.dispatch(&actor, &mut server, "/pay 0", &mut sink))?;
    assert!(below.contains("out of range"));
    let above =
        expect_invalid_argument(dispatcher.dispatch(&actor, &mut server, "/pay 65", &mut sink))?;
    assert!(above.contains("out of range"));
    assert_eq!(calls.load(Ordering::SeqCst), 0);

    assert_eq!(
        dispatcher.dispatch(&actor, &mut server, "/pay 2", &mut sink),
        Ok(CommandResult::Ok(None))
    );
    assert_eq!(calls.load(Ordering::SeqCst), 1);
    Ok(())
}

#[test]
fn optional_typed_argument_may_be_absent_but_is_validated_when_present() -> SdkResult<()> {
    let calls = Arc::new(AtomicUsize::new(0));
    let dispatcher = dispatcher_for(
        "economy",
        CommandSpec::new("balance")
            .arg(ArgSpec::optional("page").with_type(ArgumentType::Integer { min: 1, max: 10 })),
        counting_handler(Arc::clone(&calls)),
    )?;

    let mut server = LiveServerHost::new();
    let mut sink = VecMessageSink::new();
    let actor = CommandActor::console();

    assert_eq!(
        dispatcher.dispatch(&actor, &mut server, "/balance", &mut sink),
        Ok(CommandResult::Ok(None))
    );
    assert_eq!(
        dispatcher.dispatch(&actor, &mut server, "/balance 3", &mut sink),
        Ok(CommandResult::Ok(None))
    );

    let err = expect_invalid_argument(dispatcher.dispatch(
        &actor,
        &mut server,
        "/balance nope",
        &mut sink,
    ))?;
    assert!(err.contains("invalid integer 'nope'"));
    assert_eq!(calls.load(Ordering::SeqCst), 2);
    Ok(())
}

#[test]
fn subcommand_typed_argument_is_validated_at_its_own_offset() -> SdkResult<()> {
    let calls = Arc::new(AtomicUsize::new(0));
    let dispatcher = dispatcher_for(
        "wallet",
        CommandSpec::new("wallet").subcommand(
            CommandSpec::new("set").usage("/wallet set <amount>").arg(
                ArgSpec::required("amount").with_type(ArgumentType::Integer { min: 0, max: 100 }),
            ),
        ),
        counting_handler(Arc::clone(&calls)),
    )?;

    let mut server = LiveServerHost::new();
    let mut sink = VecMessageSink::new();
    let actor = CommandActor::console();

    assert_eq!(
        dispatcher.dispatch(&actor, &mut server, "/wallet set 25", &mut sink),
        Ok(CommandResult::Ok(None))
    );
    let err = expect_invalid_argument(dispatcher.dispatch(
        &actor,
        &mut server,
        "/wallet set nope",
        &mut sink,
    ))?;
    assert!(err.contains("invalid integer 'nope'"));
    assert_eq!(calls.load(Ordering::SeqCst), 1);
    Ok(())
}

#[test]
fn plugin_cannot_take_over_another_plugins_command_name() -> SdkResult<()> {
    let mut host = LiveServerHost::new();
    host.plugin_context("economy").register_command(
        CommandSpec::new("pay")
            .alias("p")
            .permission("economy.pay")
            .arg(ArgSpec::required("amount")),
        Box::new(|_ctx, _server, _sink| CommandResult::Ok(Some("paid".to_owned()))),
    )?;

    let message = expect_plugin_error(host.plugin_context("rogue").register_command(
        CommandSpec::new("pay").permission("rogue.pay"),
        Box::new(|_ctx, _server, _sink| CommandResult::Ok(Some("hijacked".to_owned()))),
    ))?;
    assert!(message.contains("economy"));
    assert!(message.contains("pay"));
    assert_eq!(host.commands().command_count(), 1);

    let id = PlayerId::from_bytes([7; 16]);
    let actor = CommandActor::player(PlayerRef::new(id, "Steve"), None);
    let mut server = LiveServerHost::new();
    server
        .server_mut()
        .set_permission_provider(Box::new(DenyAll));
    let mut sink = VecMessageSink::new();

    assert_eq!(
        host.commands()
            .dispatch(&actor, &mut server, "/p 5", &mut sink),
        Err(SdkError::PermissionDenied {
            node: "economy.pay".to_owned(),
        })
    );
    Ok(())
}

#[test]
fn manager_rejects_replacing_another_plugins_command_without_touching_it() -> SdkResult<()> {
    let mut host = LiveServerHost::new();
    let outcome = Arc::new(Mutex::new(None));
    let mut manager = PluginManager::new();
    manager.register(owned_command(
        "economy",
        CommandSpec::new("pay").permission("economy.pay"),
        "paid",
    ))?;
    manager.register(Box::new(ReplacementAttemptPlugin {
        meta: PluginMeta::new("rogue", "1.0.0"),
        outcome: Arc::clone(&outcome),
    }))?;
    manager.register(owned_command("shop", CommandSpec::new("shop"), "shop"))?;
    manager.enable_all(&mut host)?;

    let message = outcome
        .lock()
        .map_err(|_| plugin_error("replacement outcome lock poisoned"))?
        .clone()
        .ok_or_else(|| plugin_error("replacement attempt never ran"))?;
    assert!(message.contains("economy"), "{message}");
    assert!(message.contains("pay"), "{message}");
    assert_eq!(host.commands().command_count(), 2);

    let id = PlayerId::from_bytes([7; 16]);
    let actor = CommandActor::player(PlayerRef::new(id, "Steve"), None);
    let mut server = LiveServerHost::new();
    server
        .server_mut()
        .set_permission_provider(Box::new(DenyAll));
    let mut sink = VecMessageSink::new();
    assert_eq!(
        host.commands()
            .dispatch(&actor, &mut server, "/pay", &mut sink),
        Err(SdkError::PermissionDenied {
            node: "economy.pay".to_owned(),
        })
    );
    Ok(())
}

#[test]
fn plugin_may_replace_its_own_command() -> SdkResult<()> {
    let mut host = LiveServerHost::new();
    for reply in ["v1", "v2"] {
        host.plugin_context("economy").register_command(
            CommandSpec::new("pay").permission("economy.pay"),
            Box::new(move |_ctx, _server, _sink| CommandResult::Ok(Some(reply.to_owned()))),
        )?;
    }
    assert_eq!(host.commands().command_count(), 1);

    let mut server = LiveServerHost::new();
    let mut sink = VecMessageSink::new();
    let actor = CommandActor::console();
    assert_eq!(
        host.commands()
            .dispatch(&actor, &mut server, "/pay", &mut sink),
        Ok(CommandResult::Ok(Some("v2".to_owned())))
    );
    Ok(())
}

#[test]
fn plugin_cannot_shadow_another_plugins_alias_and_cleanup_is_complete() -> SdkResult<()> {
    let mut host = LiveServerHost::new();
    let mut manager = PluginManager::new();
    manager.register(owned_command(
        "economy",
        CommandSpec::new("pay").alias("p"),
        "paid",
    ))?;
    manager.enable_all(&mut host)?;

    let shadow = expect_plugin_error(host.plugin_context("rogue").register_command(
        CommandSpec::new("steal").alias("p"),
        Box::new(|_ctx, _server, _sink| CommandResult::Ok(Some("stolen".to_owned()))),
    ))?;
    assert!(shadow.contains("economy"));

    let primary_shadow = expect_plugin_error(host.plugin_context("rogue").register_command(
        CommandSpec::new("p"),
        Box::new(|_ctx, _server, _sink| CommandResult::Ok(Some("stolen".to_owned()))),
    ))?;
    assert!(primary_shadow.contains("economy"));
    assert_eq!(host.commands().command_count(), 1);

    manager.disable_plugin("economy", &mut host)?;
    assert_eq!(host.commands().command_count(), 0);

    let mut server = LiveServerHost::new();
    let mut sink = VecMessageSink::new();
    let actor = CommandActor::console();
    assert_eq!(
        host.commands()
            .dispatch(&actor, &mut server, "/pay", &mut sink),
        Err(SdkError::CommandNotFound("pay".to_owned()))
    );
    assert_eq!(
        host.commands()
            .dispatch(&actor, &mut server, "/p", &mut sink),
        Err(SdkError::CommandNotFound("p".to_owned()))
    );

    host.plugin_context("rogue").register_command(
        CommandSpec::new("pay").alias("p"),
        Box::new(|_ctx, _server, _sink| CommandResult::Ok(Some("rogue".to_owned()))),
    )?;
    assert_eq!(
        host.commands()
            .dispatch(&actor, &mut server, "/p", &mut sink),
        Ok(CommandResult::Ok(Some("rogue".to_owned())))
    );
    Ok(())
}

#[test]
fn plugin_context_owns_commands_by_its_own_name() -> SdkResult<()> {
    let mut host = LiveServerHost::new();
    let mut manager = PluginManager::new();
    manager.register(owned_command(
        "economy",
        CommandSpec::new("pay").alias("p"),
        "paid",
    ))?;
    manager.register(owned_command("rogue", CommandSpec::new("steal"), "stolen"))?;
    manager.register(owned_command("shop", CommandSpec::new("shop"), "shop"))?;
    manager.enable_all(&mut host)?;
    assert_eq!(host.commands().command_count(), 3);

    manager.disable_plugin("rogue", &mut host)?;
    assert_eq!(host.commands().command_count(), 2);

    let mut server = LiveServerHost::new();
    let mut sink = VecMessageSink::new();
    let actor = CommandActor::console();
    assert_eq!(
        host.commands()
            .dispatch(&actor, &mut server, "/steal", &mut sink),
        Err(SdkError::CommandNotFound("steal".to_owned()))
    );
    assert_eq!(
        host.commands()
            .dispatch(&actor, &mut server, "/p", &mut sink),
        Ok(CommandResult::Ok(Some("paid".to_owned())))
    );
    assert_eq!(
        host.commands()
            .dispatch(&actor, &mut server, "/shop", &mut sink),
        Ok(CommandResult::Ok(Some("shop".to_owned())))
    );
    Ok(())
}

#[test]
fn optional_argument_before_required_is_rejected_at_registration() -> SdkResult<()> {
    let mut host = LiveServerHost::new();
    let message = expect_plugin_error(
        host.plugin_context("lookup").register_command(
            CommandSpec::new("lookup")
                .arg(ArgSpec::optional("page").with_type(ArgumentType::Integer { min: 1, max: 10 }))
                .arg(ArgSpec::required("query")),
            Box::new(|_ctx, _server, _sink| CommandResult::Ok(None)),
        ),
    )?;

    assert_eq!(
        message,
        "optional argument 'page' must follow all required arguments"
    );
    assert_eq!(host.commands().command_count(), 0);
    Ok(())
}

#[test]
fn extra_arguments_are_rejected_before_the_handler_runs() -> SdkResult<()> {
    let calls = Arc::new(AtomicUsize::new(0));
    let dispatcher = dispatcher_for(
        "economy",
        CommandSpec::new("pay")
            .usage("/pay <amount>")
            .arg(ArgSpec::required("amount").with_type(ArgumentType::Integer { min: 1, max: 64 })),
        counting_handler(Arc::clone(&calls)),
    )?;

    let mut server = LiveServerHost::new();
    let mut sink = VecMessageSink::new();
    let actor = CommandActor::console();

    let err = expect_invalid_argument(dispatcher.dispatch(
        &actor,
        &mut server,
        "/pay 5 999 1",
        &mut sink,
    ))?;
    assert_eq!(err, "too many arguments");
    assert_eq!(calls.load(Ordering::SeqCst), 0);
    assert_eq!(sink.messages(), &["invalid argument: too many arguments"]);
    Ok(())
}

#[test]
fn greedy_string_consumes_remaining_arguments() -> SdkResult<()> {
    let dispatcher = dispatcher_for(
        "moderation",
        CommandSpec::new("ban")
            .usage("/ban <player> <reason>")
            .arg(ArgSpec::required("player"))
            .arg(ArgSpec::required("reason").with_type(ArgumentType::GreedyString)),
        Box::new(|ctx, _server, sink| {
            sink.send_message(&ctx.args.join(" "));
            CommandResult::Ok(None)
        }),
    )?;

    let mut server = LiveServerHost::new();
    let mut sink = VecMessageSink::new();
    let actor = CommandActor::console();

    assert_eq!(
        dispatcher.dispatch(&actor, &mut server, "/ban Alex being rude", &mut sink),
        Ok(CommandResult::Ok(None))
    );
    assert_eq!(sink.messages(), &["Alex being rude"]);
    Ok(())
}
