mod tables;

pub use tables::{ConfigIn, ConfigOut, PlayIn, PlayOut, SPECS};

pub const PING_PROTOCOL: i32 = -1;

pub struct ProtocolSpec {
    pub name: &'static str,
    pub protocol: i32,
    pub cfg_in: ConfigIn,
    pub cfg_out: ConfigOut,
    pub play_in: PlayIn,
    pub play_out: PlayOut,
    pub blocks: &'static [(u16, u16, u8)],
    pub attackable: &'static [(i32, i32)],
}

impl ProtocolSpec {
    pub fn tick_time_subscription(&self) -> &'static [u8] {
        if self.protocol >= 773 {
            &[1, 0]
        } else {
            &[0]
        }
    }

    pub fn compresses_after_login_ack(&self) -> bool {
        self.protocol >= 778
    }

    pub fn stop_digging_action(&self) -> u8 {
        if self.protocol >= 777 {
            3
        } else {
            2
        }
    }

    pub fn is_attackable(&self, entity_type: i32) -> bool {
        self.attackable
            .iter()
            .any(|(low, high)| (*low..=*high).contains(&entity_type))
    }
}

pub fn spec_for(protocol: i32) -> Option<&'static ProtocolSpec> {
    SPECS.iter().find(|spec| spec.protocol == protocol)
}

#[cfg(test)]
pub fn newest() -> &'static ProtocolSpec {
    &SPECS[SPECS.len() - 1]
}

pub fn oldest() -> &'static ProtocolSpec {
    &SPECS[0]
}

pub fn named_in(reason: &str) -> Option<&'static ProtocolSpec> {
    let lower = reason.to_ascii_lowercase();
    if !lower.contains("outdated") && !lower.contains("incompatible") {
        return None;
    }
    lower
        .split(|c: char| !(c.is_ascii_digit() || c == '.'))
        .map(|token| token.trim_matches('.'))
        .find_map(|token| {
            SPECS.iter().find(|spec| spec.name == token).or_else(|| {
                SPECS.iter().rev().find(|spec| {
                    token
                        .strip_prefix(spec.name)
                        .is_some_and(|rest| rest.starts_with('.'))
                })
            })
        })
}

pub fn closest_spec(protocol: i32) -> Option<&'static ProtocolSpec> {
    (protocol > 0).then(|| {
        SPECS
            .iter()
            .rev()
            .find(|spec| spec.protocol <= protocol)
            .unwrap_or(&SPECS[0])
    })
}

pub fn supported_list() -> String {
    SPECS
        .iter()
        .map(|spec| format!("{} ({})", spec.name, spec.protocol))
        .collect::<Vec<_>>()
        .join(", ")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn table_is_sorted_and_complete() {
        assert!(SPECS.windows(2).all(|w| w[0].protocol < w[1].protocol));
        for spec in SPECS {
            assert!(spec.play_in.chunk >= 0, "{}", spec.name);
            assert!(spec.play_in.keep_alive >= 0, "{}", spec.name);
            assert!(spec.play_out.chunk_batch_received >= 0, "{}", spec.name);
            assert!(spec.play_in.abilities >= 0, "{}", spec.name);
            assert!(spec.play_in.entity_status >= 0, "{}", spec.name);
            assert!(spec.play_out.abilities >= 0, "{}", spec.name);
            assert!(spec.play_out.held_item >= 0, "{}", spec.name);
            assert!(spec.play_out.block_place >= 0, "{}", spec.name);
            assert!(!spec.blocks.is_empty(), "{}", spec.name);
            let has_tick_times = spec.protocol >= 766;
            assert_eq!(
                spec.play_in.debug_sample >= 0,
                has_tick_times,
                "{}",
                spec.name
            );
            assert_eq!(
                spec.play_out.debug_subscribe >= 0,
                has_tick_times,
                "{}",
                spec.name
            );
        }
    }

    #[test]
    fn newer_server_uses_newest_known() {
        let closest = |protocol| closest_spec(protocol).map(|spec| spec.protocol);
        assert_eq!(closest(9999), Some(newest().protocol));
        assert_eq!(closest(774), Some(774));
        assert_eq!(closest(763), Some(764));
    }

    #[test]
    fn a_version_mismatch_kick_names_the_real_version() {
        let named = |reason| named_in(reason).map(|spec| spec.name);
        let proxy = "Unable to connect to a: Outdated server! I'm still on 1.21.11";
        assert_eq!(named(proxy), Some("1.21.11"));
        let json = r#"{"translate":"multiplayer.disconnect.incompatible","with":["1.21.1"]}"#;
        assert_eq!(named(json), Some("1.21.1"));
        assert_eq!(named("Outdated client! Please use 26.1.2."), Some("26.1"));
        assert_eq!(named("Outdated client! Please use 26.4.1"), Some("26.4.1"));
        assert_eq!(named("Outdated server! I'm still on 1.8.9"), None);
        assert_eq!(named("You are banned until 26.4"), None);
    }

    #[test]
    fn a_hidden_protocol_is_never_guessed() {
        assert!(closest_spec(-1).is_none());
        assert!(closest_spec(0).is_none());
    }

    #[test]
    fn latest_release_is_supported() {
        assert_eq!(spec_for(779).map(|spec| spec.name), Some("26.4.1"));
        assert_eq!(spec_for(778).map(|spec| spec.name), Some("26.4"));
    }
}
