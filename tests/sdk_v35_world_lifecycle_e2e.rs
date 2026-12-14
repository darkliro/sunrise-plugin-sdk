//! v3.5.0 world lifecycle: create, unload, and delete through `ChunkWorldHost`.

use sunrise_plugin_sdk::chunk_world::WorldCreateOptions;
use sunrise_plugin_sdk::prelude::*;

fn add_overworld(host: &mut LiveServerHost) -> SdkResult<WorldId> {
    let overworld = WorldId::new("overworld")?;
    host.server_mut()
        .add_world(MockWorld::new(overworld.clone()));
    Ok(overworld)
}

#[test]
fn create_unload_delete_round_trip_through_chunk_world_host() -> SdkResult<()> {
    let mut host = LiveServerHost::new();
    let overworld = add_overworld(&mut host)?;
    let creative = WorldId::new("creative")?;
    let owner = host.plugin_context("test").chunk_ticket_owner();

    let ctx: &mut dyn ServerContext = &mut host;
    ctx.chunk_world_host()
        .ok_or_else(|| SdkError::Unsupported("chunk".to_owned()))?
        .create_world(&owner, &creative, WorldCreateOptions::new())?;
    assert!(
        ctx.chunk_world_host()
            .ok_or_else(|| SdkError::Unsupported("chunk".to_owned()))?
            .world_uuid(&creative)
            .is_some()
    );
    assert!(ctx.world_ids().contains(&creative));
    assert!(matches!(
        ctx.chunk_world_host()
            .ok_or_else(|| SdkError::Unsupported("chunk".to_owned()))?
            .create_world(&owner, &creative, WorldCreateOptions::new()),
        Err(SdkError::InvalidArgument(_))
    ));

    assert!(
        ctx.chunk_world_host()
            .ok_or_else(|| SdkError::Unsupported("chunk".to_owned()))?
            .unload_world(&owner, &creative)?
    );
    assert!(!ctx.world_ids().contains(&creative));
    assert!(
        !ctx.chunk_world_host()
            .ok_or_else(|| SdkError::Unsupported("chunk".to_owned()))?
            .unload_world(&owner, &creative)?
    );

    ctx.chunk_world_host()
        .ok_or_else(|| SdkError::Unsupported("chunk".to_owned()))?
        .create_world(&owner, &creative, WorldCreateOptions::new())?;
    assert!(
        ctx.chunk_world_host()
            .ok_or_else(|| SdkError::Unsupported("chunk".to_owned()))?
            .delete_world(&owner, &creative)?
    );
    assert!(
        !ctx.chunk_world_host()
            .ok_or_else(|| SdkError::Unsupported("chunk".to_owned()))?
            .delete_world(&owner, &creative)?
    );
    assert!(matches!(
        ctx.chunk_world_host()
            .ok_or_else(|| SdkError::Unsupported("chunk".to_owned()))?
            .delete_world(&owner, &overworld),
        Err(SdkError::InvalidArgument(_))
    ));
    assert!(
        !ctx.chunk_world_host()
            .ok_or_else(|| SdkError::Unsupported("chunk".to_owned()))?
            .unload_world(&owner, &overworld)?
    );
    assert!(ctx.world_ids().contains(&overworld));
    Ok(())
}

#[test]
fn created_world_is_live_for_scoped_access() -> SdkResult<()> {
    let mut host = LiveServerHost::new();
    let overworld = add_overworld(&mut host)?;
    let creative = WorldId::new("creative")?;
    let owner = host.plugin_context("test").chunk_ticket_owner();
    host.chunk_world_host()
        .ok_or_else(|| SdkError::Unsupported("chunk".to_owned()))?
        .create_world(&owner, &creative, WorldCreateOptions::new())?;

    assert!(ServerContext::with_world(
        &mut host,
        &creative,
        &mut |world| {
            assert_eq!(world.id(), &creative);
        }
    ));
    assert!(ServerContext::with_world(
        &mut host,
        &overworld,
        &mut |_world| {}
    ));
    Ok(())
}
