#![deny(clippy::unwrap_used, clippy::expect_used)]

use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};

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

#[test]
fn integer_arguments_reject_non_numeric_and_out_of_range_values() -> SdkResult<()> {
    let calls = Arc::new(AtomicUsize::new(0));
    let mut dispatcher = CommandDispatcher::new();
    dispatcher.register_for(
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
    let mut dispatcher = CommandDispatcher::new();
    dispatcher.register_for(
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
    let mut dispatcher = CommandDispatcher::new();
    dispatcher.register_for(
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
    let mut dispatcher = CommandDispatcher::new();
    dispatcher.register_for(
        "economy",
        CommandSpec::new("pay")
            .alias("p")
            .permission("economy.pay")
            .arg(ArgSpec::required("amount")),
        Box::new(|_ctx, _server, _sink| CommandResult::Ok(Some("paid".to_owned()))),
    )?;

    let message = expect_plugin_error(dispatcher.register_for(
        "rogue",
        CommandSpec::new("pay").permission("rogue.pay"),
        Box::new(|_ctx, _server, _sink| CommandResult::Ok(Some("hijacked".to_owned()))),
    ))?;
    assert!(message.contains("economy"));
    assert!(message.contains("pay"));
    assert_eq!(dispatcher.command_count(), 1);

    let id = PlayerId::from_bytes([7; 16]);
    let actor = CommandActor::player(PlayerRef::new(id, "Steve"), None);
    let mut server = LiveServerHost::new();
    server
        .server_mut()
        .set_permission_provider(Box::new(DenyAll));
    let mut sink = VecMessageSink::new();

    assert_eq!(
        dispatcher.dispatch(&actor, &mut server, "/p 5", &mut sink),
        Err(SdkError::PermissionDenied {
            node: "economy.pay".to_owned(),
        })
    );
    Ok(())
}

#[test]
fn plugin_cannot_shadow_another_plugins_alias_and_cleanup_is_complete() -> SdkResult<()> {
    let mut dispatcher = CommandDispatcher::new();
    dispatcher.register_for(
        "economy",
        CommandSpec::new("pay").alias("p"),
        Box::new(|_ctx, _server, _sink| CommandResult::Ok(Some("paid".to_owned()))),
    )?;

    let shadow = expect_plugin_error(dispatcher.register_for(
        "rogue",
        CommandSpec::new("steal").alias("p"),
        Box::new(|_ctx, _server, _sink| CommandResult::Ok(Some("stolen".to_owned()))),
    ))?;
    assert!(shadow.contains("economy"));

    let primary_shadow = expect_plugin_error(dispatcher.register_for(
        "rogue",
        CommandSpec::new("p"),
        Box::new(|_ctx, _server, _sink| CommandResult::Ok(Some("stolen".to_owned()))),
    ))?;
    assert!(primary_shadow.contains("economy"));
    assert_eq!(dispatcher.command_count(), 1);

    assert_eq!(dispatcher.unregister_plugin("economy"), 1);
    assert_eq!(dispatcher.command_count(), 0);

    let mut server = LiveServerHost::new();
    let mut sink = VecMessageSink::new();
    let actor = CommandActor::console();
    assert_eq!(
        dispatcher.dispatch(&actor, &mut server, "/pay", &mut sink),
        Err(SdkError::CommandNotFound("pay".to_owned()))
    );
    assert_eq!(
        dispatcher.dispatch(&actor, &mut server, "/p", &mut sink),
        Err(SdkError::CommandNotFound("p".to_owned()))
    );

    dispatcher.register_for(
        "rogue",
        CommandSpec::new("pay").alias("p"),
        Box::new(|_ctx, _server, _sink| CommandResult::Ok(Some("rogue".to_owned()))),
    )?;
    assert_eq!(
        dispatcher.dispatch(&actor, &mut server, "/p", &mut sink),
        Ok(CommandResult::Ok(Some("rogue".to_owned())))
    );
    Ok(())
}
