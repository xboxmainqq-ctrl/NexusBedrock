//! Bedrock block-state migration rules ported from Nukkit-MOT's
//! BlockStateUpdater_1_26_60.

use crate::nbt::NbtValue;

fn compound_string<'a>(entries: &'a [(String, NbtValue)], key: &str) -> Option<&'a str> {
    entries.iter().find_map(|(name, value)| {
        if name == key {
            if let NbtValue::String(value) = value {
                return Some(value.as_str());
            }
        }
        None
    })
}

fn add_if_missing(entries: &mut Vec<(String, NbtValue)>, key: &str, value: NbtValue) {
    if !entries.iter().any(|(name, _)| name == key) {
        entries.push((key.to_owned(), value));
    }
}

/// Adds the state properties introduced by Bedrock 1.26.60.
///
/// Existing values are never overwritten, matching Cloudburst's `tryAdd` updater rules.
pub fn upgrade_block_state_1_26_60(state: &NbtValue) -> NbtValue {
    let NbtValue::Compound(root) = state else {
        return state.clone();
    };
    let Some(name) = compound_string(root, "name") else {
        return state.clone();
    };

    let properties: Vec<(&str, NbtValue)> = match name {
        "minecraft:fire" => vec![
            ("minecraft:connection_up", NbtValue::Byte(0)),
            ("minecraft:connection_north", NbtValue::Byte(0)),
            ("minecraft:connection_east", NbtValue::Byte(0)),
            ("minecraft:connection_south", NbtValue::Byte(0)),
            ("minecraft:connection_west", NbtValue::Byte(0)),
        ],
        "minecraft:chorus_plant" => vec![
            ("minecraft:connection_up", NbtValue::Byte(0)),
            ("minecraft:connection_down", NbtValue::Byte(0)),
            ("minecraft:connection_north", NbtValue::Byte(0)),
            ("minecraft:connection_east", NbtValue::Byte(0)),
            ("minecraft:connection_south", NbtValue::Byte(0)),
            ("minecraft:connection_west", NbtValue::Byte(0)),
        ],
        "minecraft:redstone_wire" => vec![
            ("redstone_north", NbtValue::String("none".into())),
            ("redstone_east", NbtValue::String("none".into())),
            ("redstone_south", NbtValue::String("none".into())),
            ("redstone_west", NbtValue::String("none".into())),
        ],
        _ => return state.clone(),
    };

    let mut upgraded = root.clone();
    let Some((_, states)) = upgraded.iter_mut().find(|(key, _)| key == "states") else {
        return state.clone();
    };
    let NbtValue::Compound(states) = states else {
        return state.clone();
    };
    for (key, value) in properties {
        add_if_missing(states, key, value);
    }
    NbtValue::Compound(upgraded)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn block(name: &str, states: Vec<(String, NbtValue)>) -> NbtValue {
        NbtValue::Compound(vec![
            ("name".into(), NbtValue::String(name.into())),
            ("states".into(), NbtValue::Compound(states)),
            ("version".into(), NbtValue::Int(18168865)),
        ])
    }

    fn states(value: &NbtValue) -> &[(String, NbtValue)] {
        let NbtValue::Compound(root) = value else {
            panic!("compound root");
        };
        let Some((_, NbtValue::Compound(states))) = root.iter().find(|(name, _)| name == "states")
        else {
            panic!("states compound");
        };
        states
    }

    #[test]
    fn fire_gets_all_1_26_60_connection_defaults() {
        let upgraded = upgrade_block_state_1_26_60(&block("minecraft:fire", Vec::new()));
        let states = states(&upgraded);
        for key in [
            "minecraft:connection_up",
            "minecraft:connection_north",
            "minecraft:connection_east",
            "minecraft:connection_south",
            "minecraft:connection_west",
        ] {
            assert!(states
                .iter()
                .any(|(name, value)| name == key && *value == NbtValue::Byte(0)));
        }
    }

    #[test]
    fn chorus_plant_gets_six_connection_defaults() {
        let upgraded = upgrade_block_state_1_26_60(&block("minecraft:chorus_plant", Vec::new()));
        assert_eq!(states(&upgraded).len(), 6);
    }

    #[test]
    fn redstone_wire_gets_four_none_connections() {
        let upgraded = upgrade_block_state_1_26_60(&block("minecraft:redstone_wire", Vec::new()));
        assert_eq!(states(&upgraded).len(), 4);
        assert!(states(&upgraded)
            .iter()
            .all(|(_, value)| { *value == NbtValue::String("none".into()) }));
    }

    #[test]
    fn existing_properties_are_not_overwritten() {
        let original = block(
            "minecraft:fire",
            vec![("minecraft:connection_up".into(), NbtValue::Byte(1))],
        );
        let upgraded = upgrade_block_state_1_26_60(&original);
        assert_eq!(
            states(&upgraded)
                .iter()
                .find(|(name, _)| name == "minecraft:connection_up")
                .unwrap()
                .1,
            NbtValue::Byte(1)
        );
        assert_eq!(states(&upgraded).len(), 5);
    }

    #[test]
    fn unrelated_block_states_remain_unchanged() {
        let original = block("minecraft:stone", Vec::new());
        assert_eq!(upgrade_block_state_1_26_60(&original), original);
    }
}
