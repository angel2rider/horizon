//! The `player_shield_disable` hook: declarations the mod API generator reads (see `hooks/mod.rs`).
// catalog-order: 0309

pub trait Hooks {
    /// Paper's `PlayerShieldDisableEvent`: a server player's shield was disabled by a blocked
    /// melee hit, for `ticks` ticks of cooldown. It fires immediately before the cooldown is
    /// set: change `ticks` to lengthen or shorten the shield stun window (0 starts no
    /// cooldown), or return `Flow::Cancel` to skip starting it. Either way the raised item
    /// still stops being used and its disabled sound still plays, as a cancelled
    /// `player_item_cooldown` leaves them. Server-side.
    #[notes = r#"**Migration (`player_shield_disable`, now version 2):** the hook is cancellable and its `ticks` are writable, as Paper's `PlayerShieldDisableEvent` allows. Listeners now return `Flow` (`Flow::Cancel` skips the cooldown; `Flow::Continue` keeps the - possibly changed - `ticks`) where version 1 was listen-only."#]
    #[hook(
        side = "server",
        contract = "cancel",
        out = "cancel",
        neoforge = "none (NeoForge has no such event)",
        paper = "PlayerShieldDisableEvent",
        version = 2,
        cancellable = true
    )]
    fn player_shield_disable();
}
