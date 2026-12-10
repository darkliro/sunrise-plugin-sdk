//! v3.5.0 world lifecycle: create, unload, and delete through `ServerContext`.

use sunrise_plugin_sdk::prelude::*;

fn add_overworld(host: &mut LiveServerHost) -> SdkResult<WorldId> {
    let overworld = WorldId::new("overworld")?;
    host.server_mut()
        .add_world(MockWorld::new(overworld.clone()));
    Ok(overworld)
}

#[test]
fn create_unload_delete_round_trip_through_dyn_context() -> SdkResult<()> {
    let mut host = LiveServerHost::new();
    let overworld = add_overworld(&mut host)?;
    let creative = WorldId::new("creative")?;

    let ctx: &mut dyn ServerContext = &mut host;
    ctx.create_world(&creative)?;
    assert!(ctx.world_ids().contains(&creative));
    assert!(matches!(
        ctx.create_world(&creative),
        Err(SdkError::InvalidArgument(_))
    ));

    assert!(ctx.unload_world(&creative)?);
    assert!(!ctx.world_ids().contains(&creative));
    assert!(!ctx.unload_world(&creative)?);

    ctx.create_world(&creative)?;
    assert!(ctx.delete_world(&creative)?);
    assert!(!ctx.delete_world(&creative)?);
    assert!(matches!(
        ctx.delete_world(&overworld),
        Err(SdkError::InvalidArgument(_))
    ));
    assert!(!ctx.unload_world(&overworld)?);
    assert!(ctx.world_ids().contains(&overworld));
    Ok(())
}

#[test]
fn created_world_is_live_for_scoped_access() -> SdkResult<()> {
    let mut host = LiveServerHost::new();
    let overworld = add_overworld(&mut host)?;
    let creative = WorldId::new("creative")?;
    ServerContext::create_world(&mut host, &creative)?;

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
