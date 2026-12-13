//! A server player's client state for mods: the protocol and language their
//! connection stated (`player_protocol`, `player_locale`), their crouch
//! (`player_set_sneaking`) and a mod profile property taken back
//! (`player_remove_profile_property`).
use super::Game;
use super::native_server::PlayerRead;
use mod_api::PlayerRef;

impl Game<'_> {
    /// The protocol number the player's client stated in its handshake: a
    /// guest's own (`PlayerSender.older_client`, the version their
    /// `ClientIntentionPacket.protocol` asked for), the game's own protocol for
    /// the single-player owner, whose client runs this build, and none for a
    /// fake player, whose connection is made up.
    pub(super) fn player_protocol(&self, player: PlayerRef) -> Option<i32> {
        if self.remote.is_some() {
            return None;
        }
        match self.player_handle_read(player)? {
            PlayerRead::Acting { .. } => {
                if self.lan_acting_fake {
                    return None;
                }
                let version = match self.lan_acting {
                    Some(conn) => self.lan.as_ref()?.hub.guest(conn)?.sender.older_client,
                    // The owner without a connection of their own: their client
                    // is this game, which speaks the pinned protocol.
                    None => None,
                };
                Some(version.map_or(horizon_protocol::PROTOCOL_VERSION, |v| v.protocol()))
            }
            PlayerRead::Guest(guest) => (!guest.is_fake()).then(|| {
                guest
                    .sender
                    .older_client
                    .map_or(horizon_protocol::PROTOCOL_VERSION, |v| v.protocol())
            }),
        }
    }

    /// The language the player's client announced in its settings: a guest's
    /// own connection's answer, and the single-player owner's own language.
    /// None for a fake player and on a client.
    pub(super) fn player_locale(&self, player: PlayerRef) -> Option<String> {
        if self.remote.is_some() {
            return None;
        }
        match self.player_handle_read(player)? {
            PlayerRead::Acting { .. } => {
                if self.lan_acting_fake {
                    return None;
                }
                match self.lan_acting {
                    Some(conn) => Some(self.lan.as_ref()?.hub.guest(conn)?.info.language.clone()),
                    // The owner's own client: the language this window applies.
                    None => Some(horizon_client::lang::code()),
                }
            }
            PlayerRead::Guest(guest) => (!guest.is_fake()).then(|| guest.info.language.clone()),
        }
    }

    /// Sets a server player's crouch: a guest's sneaking state and the shift
    /// bit of their input together; the acting or single-player owner's own
    /// shift key. Their client's next input packet says what it really holds.
    pub(super) fn player_set_sneaking(&mut self, player: PlayerRef, sneaking: bool) -> bool {
        if self.remote.is_some() {
            return false;
        }
        let Some(read) = self.player_handle_read(player) else {
            return false;
        };
        // The player whose state is in place: the single-player owner, or a
        // guest mid-turn. Their live body takes the shift; the others' record
        // takes the sneaking state and the shift bit of their input together,
        // so their own copy crouches until their client says otherwise.
        let in_place = matches!(read, PlayerRead::Acting { .. });
        let fake = self.lan_acting_fake;
        if in_place {
            if fake {
                return false;
            }
            let Some(p) = self.player.as_mut() else {
                return false;
            };
            p.shift_key_down = sneaking;
            return true;
        }
        let Some(conn) = self.online_player_record(player).map(|g| g.conn) else {
            return false;
        };
        let Some(host) = self.lan.as_mut() else {
            return false;
        };
        host.hub
            .update_guest(conn, |g| {
                g.sneaking = sneaking;
                // `ServerboundPlayerInputPacket`'s shift bit.
                g.input = if sneaking {
                    g.input | 32
                } else {
                    g.input & !32
                };
            })
            .is_some()
    }

    /// Removes the player's own copy of the mod profile property `name`, so
    /// their login's property of that name takes its place again.
    pub(super) fn player_remove_profile_property(&mut self, player: PlayerRef, name: &str) -> bool {
        if self.remote.is_some() || name.is_empty() {
            return false;
        }
        let Some(conn) = self.online_player_record(player).map(|g| g.conn) else {
            return false;
        };
        let Some(host) = self.lan.as_mut() else {
            return false;
        };
        let Some(i) = host.hub.guests.connection_index(conn) else {
            return false;
        };
        if !host.hub.guests[i]
            .profile_overrides
            .iter()
            .any(|p| p.name == name)
        {
            return false;
        }
        host.hub.guests.update(i, |g| {
            g.profile_overrides.retain(|p| p.name != name);
        });
        true
    }
}

#[cfg(test)]
mod tests {
    use super::super::native_guest_turn_tests::with_guests;

    /// A guest's protocol and locale are their connection's: the pinned
    /// protocol for a client of this build, and the language their settings
    /// carry. A fake player has neither.
    #[test]
    #[ignore = "daily"]
    fn a_guests_protocol_and_locale_are_their_connections() {
        with_guests(|game| {
            let guest = game.player(13).unwrap();
            assert_eq!(
                game.player_protocol(guest),
                Some(horizon_protocol::PROTOCOL_VERSION),
                "a client of this build states the pinned protocol"
            );
            assert_eq!(
                game.player_locale(guest).as_deref(),
                Some("en_us"),
                "the fixture's client information"
            );
            // The acting player is their own read during their turn.
            game.as_guest(13, |game| {
                assert_eq!(
                    game.player_protocol(guest),
                    Some(horizon_protocol::PROTOCOL_VERSION)
                );
                assert_eq!(game.player_locale(guest).as_deref(), Some("en_us"));
            })
            .unwrap();
            // A stale handle, and a fake player, have nothing to read.
            let stale = mod_api::__private::game::player_ref(
                mod_api::EntityRef::new(
                    mod_api::WorldEpoch::new(guest.entity().epoch().get() + 1),
                    guest.entity().id(),
                ),
                guest.uuid(),
            );
            assert_eq!(game.player_protocol(stale), None);
            assert_eq!(game.player_locale(stale), None);
            let fake = game
                .lan
                .as_ref()
                .unwrap()
                .hub
                .guests
                .iter()
                .find(|g| g.is_fake() && g.placed)
                .map(|g| g.uuid)
                .and_then(|uuid| game.player(uuid));
            if let Some(fake) = fake {
                assert_eq!(game.player_protocol(fake), None);
                assert_eq!(game.player_locale(fake), None);
            }
        });
    }

    /// A guest's crouch is set with their shift key, and let go the same way;
    /// an unknown handle and a client change nothing.
    #[test]
    #[ignore = "daily"]
    fn a_guests_crouch_follows_the_set_sneaking_call() {
        with_guests(|game| {
            let guest = game.player(13).unwrap();
            let sneak =
                |game: &Game<'_>| game.lan.as_ref().unwrap().hub.guest(13).unwrap().sneaking;
            assert!(game.player_set_sneaking(guest, true));
            assert!(sneak(game));
            assert_eq!(
                game.lan.as_ref().unwrap().hub.guest(13).unwrap().input & 32,
                32,
                "the shift bit of their input"
            );
            assert!(game.player_set_sneaking(guest, false));
            assert!(!sneak(game));
            assert_eq!(
                game.lan.as_ref().unwrap().hub.guest(13).unwrap().input & 32,
                0
            );
        });
    }

    /// A mod's profile property is taken back by name: the overrides lose it,
    /// and the login's own property of that name is what reads again.
    #[test]
    #[ignore = "daily"]
    fn a_mods_profile_property_is_removed_by_name() {
        with_guests(|game| {
            let guest = game.player(13).unwrap();
            let overrides = |game: &Game<'_>| {
                game.lan
                    .as_ref()
                    .unwrap()
                    .hub
                    .guest(13)
                    .unwrap()
                    .profile_overrides
                    .clone()
            };
            assert!(
                !game.player_remove_profile_property(guest, "skinsrestorer:skin"),
                "nothing to remove yet"
            );
            assert!(game.player_set_profile_property(guest, "skinsrestorer:skin", "value", None,));
            assert_eq!(overrides(game).len(), 1);
            assert!(game.player_remove_profile_property(guest, "skinsrestorer:skin"));
            assert!(overrides(game).is_empty());
            assert!(
                !game.player_remove_profile_property(guest, "skinsrestorer:skin"),
                "removed once only"
            );
        });
    }
}
