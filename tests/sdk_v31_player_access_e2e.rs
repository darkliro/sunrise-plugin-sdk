#![deny(clippy::unwrap_used, clippy::expect_used)]

use sunrise_plugin_sdk::prelude::*;

#[test]
fn with_player_runs_for_known_player_and_writes_persist() -> SdkResult<()> {
    let mut host = LiveServerHost::new();
    let world = WorldId::new("overworld")?;
    let alex = PlayerId::new(11);
    host.server_mut().add_player(MockPlayer::new(
        alex,
        "Alex",
        Location::at(world, 0.0, 64.0, 0.0),
    ));

    let mut calls = 0;
    assert!(host.server_mut().with_player(alex, &mut |player| {
        calls += 1;
        player.set_exp_level(7);
    }));
    assert_eq!(calls, 1);

    let mut observed = None;
    assert!(host.server_mut().with_player(alex, &mut |player| {
        observed = Some((player.name().to_owned(), player.exp_level()));
    }));
    assert_eq!(observed, Some(("Alex".to_owned(), 7)));
    Ok(())
}

#[test]
fn with_player_unknown_id_returns_false_without_calling_closure() {
    let mut host = LiveServerHost::new();
    let mut calls = 0;
    let found = host
        .server_mut()
        .with_player(PlayerId::new(999), &mut |_player| calls += 1);
    assert!(!found);
    assert_eq!(calls, 0);
}

#[test]
fn online_players_lists_player_id_order_and_names_match_case_insensitively() -> SdkResult<()> {
    let mut host = LiveServerHost::new();
    let world = WorldId::new("overworld")?;
    let alex = PlayerId::new(11);
    let bob = PlayerId::new(22);
    let carol = PlayerId::new(33);
    host.server_mut().add_player(MockPlayer::new(
        carol,
        "Carol",
        Location::at(world.clone(), 2.0, 64.0, 0.0),
    ));
    host.server_mut().add_player(MockPlayer::new(
        alex,
        "Alex",
        Location::at(world.clone(), 0.0, 64.0, 0.0),
    ));
    host.server_mut().add_player(MockPlayer::new(
        bob,
        "Bob",
        Location::at(world, 1.0, 64.0, 0.0),
    ));

    assert_eq!(
        host.server().online_players(),
        vec![
            PlayerRef::new(alex, "Alex"),
            PlayerRef::new(bob, "Bob"),
            PlayerRef::new(carol, "Carol"),
        ]
    );
    assert_eq!(host.server().player_by_name("aLeX"), Some(alex));
    assert_eq!(host.server().player_by_name("CAROL"), Some(carol));
    assert_eq!(host.server().player_by_name("missing"), None);
    Ok(())
}

fn names_from_context(context: &dyn ServerContext, prefix: &str) -> Vec<String> {
    let prefix = prefix.to_ascii_lowercase();
    context
        .online_players()
        .into_iter()
        .map(|player| player.name)
        .filter(|name| name.to_ascii_lowercase().starts_with(&prefix))
        .collect()
}

#[test]
fn tab_completer_reads_online_players_through_dyn_server_context() -> SdkResult<()> {
    let mut host = LiveServerHost::new();
    host.plugin_context("messaging")
        .register_command_with_completer(
            CommandSpec::new("msg").arg(ArgSpec::required("player")),
            Box::new(|_ctx, _server, _sink| CommandResult::Ok(None)),
            Box::new(|_ctx, server, _arg_index, prefix| names_from_context(server, prefix)),
        )?;

    let world = WorldId::new("overworld")?;
    host.server_mut().add_player(MockPlayer::new(
        PlayerId::new(1),
        "Alex",
        Location::at(world.clone(), 0.0, 64.0, 0.0),
    ));
    host.server_mut().add_player(MockPlayer::new(
        PlayerId::new(2),
        "Bob",
        Location::at(world, 0.0, 64.0, 0.0),
    ));

    let actor = CommandActor::console();
    let context: &dyn ServerContext = &host;
    assert_eq!(
        host.commands().tab_complete(&actor, context, "/msg al"),
        vec!["Alex"]
    );
    assert_eq!(
        host.commands().tab_complete(&actor, context, "/msg "),
        vec!["Alex", "Bob"]
    );
    Ok(())
}

#[test]
fn teleport_shaped_two_call_flow_mutates_actor() -> SdkResult<()> {
    let mut host = LiveServerHost::new();
    let world = WorldId::new("overworld")?;
    let alex = PlayerId::new(1);
    let bob = PlayerId::new(2);
    host.server_mut().add_player(MockPlayer::new(
        alex,
        "Alex",
        Location::at(world.clone(), 1.0, 64.0, 1.0),
    ));
    host.server_mut().add_player(MockPlayer::new(
        bob,
        "Bob",
        Location::at(world, 40.0, 70.0, 40.0),
    ));

    let mut dest = None;
    assert!(host.server_mut().with_player(bob, &mut |player| {
        dest = Some(player.location());
    }));
    let dest = dest.ok_or_else(|| SdkError::PluginError("dest".to_owned()))?;

    let mut teleported = None;
    assert!(host.server_mut().with_player(alex, &mut |player| {
        teleported = Some(player.teleport(dest.clone()));
    }));
    assert!(matches!(teleported, Some(Ok(()))));

    let mut alex_location = None;
    assert!(host.server_mut().with_player(alex, &mut |player| {
        alex_location = Some(player.location());
    }));
    assert_eq!(alex_location.as_ref(), Some(&dest));
    Ok(())
}
