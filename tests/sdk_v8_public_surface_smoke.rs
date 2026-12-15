use sunrise_plugin_sdk::custom_entity::{
    CustomEntityEngine, CustomEntityHandle, CustomEntityHost, CustomEntityOwner,
    MAX_CUSTOM_ENTITIES_GLOBAL, MAX_CUSTOM_ENTITIES_PER_PLUGIN, MAX_NBT_ENTITY_BYTES,
};
use sunrise_plugin_sdk::effect::{
    EffectEngine, EffectHost, EffectOwner, EffectPacket, MAX_EFFECT_PACKETS_PER_SECOND,
    MAX_PENDING_EFFECT_PACKETS,
};
use sunrise_plugin_sdk::hologram::{
    Billboard, BillboardMode, DEFAULT_TEXT_DISPLAY_LINE_WIDTH, HologramEngine, HologramHost,
    HologramOwner, HologramPacket, TextDisplayHandle, TextDisplaySnapshot, TextDisplayTransform,
};
use sunrise_plugin_sdk::prelude::*;

#[test]
fn prelude_exposes_the_v8_public_surface() -> SdkResult<()> {
    assert_eq!(CURRENT_API_VERSION, ApiVersion::new(8, 0));
    assert_eq!(
        PluginMeta::new("smoke", "1.0.0")
            .with_api_version(ApiVersion::new(8, 0))
            .api_version,
        Some(ApiVersion::new(8, 0))
    );

    assert_eq!(MAX_EFFECT_PACKETS_PER_SECOND, 256);
    assert_eq!(MAX_PENDING_EFFECT_PACKETS, 1024);
    assert_eq!(MAX_CUSTOM_ENTITIES_PER_PLUGIN, 256);
    assert_eq!(MAX_CUSTOM_ENTITIES_GLOBAL, 4_096);
    assert_eq!(MAX_NBT_ENTITY_BYTES, 262_144);
    assert_eq!(DEFAULT_TEXT_DISPLAY_LINE_WIDTH, 200);
    assert_eq!(Billboard::default(), Billboard::Fixed);
    let _alias: BillboardMode = Billboard::Center;
    let _transform = TextDisplayTransform::default();
    let _handle = TextDisplayHandle(1);
    let _entity_handle = CustomEntityHandle(1);

    let mut hologram = HologramEngine::new();
    let mut effect = EffectEngine::new();
    let mut custom_entity = CustomEntityEngine::new();
    fn object_safe(
        _: &mut dyn HologramHost,
        _: &mut dyn EffectHost,
        _: &mut dyn CustomEntityHost,
    ) {
    }
    object_safe(&mut hologram, &mut effect, &mut custom_entity);
    assert_eq!(hologram.budget().bytes_per_second, 65_536);
    assert_eq!(effect.budget().bytes_per_second, 65_536);
    let _ = HologramPacket::RemoveTextDisplay {
        handle: TextDisplayHandle(1),
    };
    fn packet_owner(packet: &EffectPacket) -> &str {
        packet.owner()
    }
    let _ = packet_owner;
    let _snapshot: Option<TextDisplaySnapshot> = None;

    Ok(())
}

#[test]
fn v8_owner_tokens_are_minted_by_the_context() {
    fn assert_owned<T: Clone + Send + Sync + 'static>() {}
    assert_owned::<HologramOwner>();
    assert_owned::<EffectOwner>();
    assert_owned::<CustomEntityOwner>();

    let mut host = LiveServerHost::new();
    let (hologram, effect, custom_entity) = {
        let ctx = host.plugin_context("surface8");
        (
            ctx.hologram_owner(),
            ctx.effect_owner(),
            ctx.custom_entity_owner(),
        )
    };
    let generation = hologram.generation();
    assert_eq!(hologram.plugin_name(), "surface8");
    assert_eq!(effect.plugin_name(), "surface8");
    assert_eq!(custom_entity.plugin_name(), "surface8");
    assert_eq!(effect.generation(), generation);
    assert_eq!(custom_entity.generation(), generation);
    assert!(owner_generation_ceiling() >= generation);

    assert!(ServerContext::hologram_host(&mut host).is_none());
    assert!(ServerContext::effect_host(&mut host).is_none());
    assert!(ServerContext::custom_entity_host(&mut host).is_none());
    let names = capabilities(&mut host);
    assert!(!names.contains(&"hologram"));
    assert!(!names.contains(&"effect"));
    assert!(!names.contains(&"custom_entity"));
}

#[test]
fn hologram_effect_and_custom_entity_engines_run_the_v8_seams() -> SdkResult<()> {
    let mut host = LiveServerHost::new();
    let (hologram_owner, effect_owner, entity_owner) = {
        let ctx = host.plugin_context("surface8");
        (
            ctx.hologram_owner(),
            ctx.effect_owner(),
            ctx.custom_entity_owner(),
        )
    };
    let world = WorldId::new("surface8")?;
    let location = Location::at(world.clone(), 1.0, 64.0, 2.0);

    let mut hologram = HologramEngine::with_budget(PacketBudget::default());
    let handle = HologramHost::spawn_text_display(
        &mut hologram,
        &hologram_owner,
        &world,
        &location,
        &[Component::text("hello")],
    )?;
    assert_eq!(hologram.display_count(), 1);
    assert_eq!(hologram.text_display_owner(handle), Some("surface8"));
    HologramHost::update_text_display(
        &mut hologram,
        &hologram_owner,
        handle,
        &[Component::text("updated")],
    )?;
    assert_eq!(
        hologram.text_display_lines(handle),
        Some(&[Component::text("updated")][..])
    );
    HologramHost::remove_text_display(&mut hologram, &hologram_owner, handle)?;
    assert_eq!(hologram.display_count(), 0);

    let mut effects = EffectEngine::new();
    let particle = Particle::new(
        NamespacedKey::from_static("minecraft", "flame"),
        4,
        0.1,
        0.2,
        0.3,
        0.05,
    );
    EffectHost::spawn_particle(&mut effects, &effect_owner, &location, &particle)?;
    let sound = Sound::new(
        NamespacedKey::from_static("minecraft", "entity.experience_orb.pickup"),
        SoundCategory::Master,
        1.0,
        1.0,
    )?;
    EffectHost::play_sound(&mut effects, &effect_owner, PlayerId::new(1), &sound)?;
    assert_eq!(effects.packets().len(), 2);
    assert_eq!(effects.packets()[0].owner(), "surface8");
    assert_eq!(effects.cleanup_plugin_direct("surface8"), 2);

    let mut entities = CustomEntityEngine::new();
    let nbt = NbtCompound::new();
    let entity = CustomEntityHost::spawn_nbt_entity(
        &mut entities,
        &entity_owner,
        &world,
        &location,
        &nbt,
    )?;
    assert_eq!(
        CustomEntityHost::custom_entity_count(&entities, &entity_owner),
        1
    );
    assert!(entities.entity_nbt(entity).is_some());
    assert!(entities.entity_world_location(entity).is_some());
    CustomEntityHost::remove_nbt_entity(&mut entities, &entity_owner, entity)?;
    assert_eq!(
        CustomEntityHost::custom_entity_count(&entities, &entity_owner),
        0
    );

    Ok(())
}
