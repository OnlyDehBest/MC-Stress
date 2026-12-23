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

pub fn closest_spec(protocol: i32) -> &'static ProtocolSpec {
    SPECS
        .iter()
        .rev()
        .find(|spec| spec.protocol <= protocol)
        .unwrap_or(&SPECS[0])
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
        assert_eq!(closest_spec(9999).protocol, newest().protocol);
        assert_eq!(closest_spec(774).protocol, 774);
        assert_eq!(closest_spec(763).protocol, 764);
    }

    #[test]
    fn latest_release_is_supported() {
        assert_eq!(spec_for(779).map(|spec| spec.name), Some("26.4.1"));
        assert_eq!(spec_for(778).map(|spec| spec.name), Some("26.4"));
    }
}
