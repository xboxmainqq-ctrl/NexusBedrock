//! Nukkit-MOT entity NBT compatibility adapter.
//!
//! This module ports the serializer-side normalization contract. Entity and block registries
//! are injected by the caller so this layer stays independent from the runtime registries.

use crate::nbt::NbtValue;

const ENTITY_COORDINATES_MAX_VALUE: f64 = 2_100_000_000.0;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EntityNbtLoadStatus {
    Loadable,
    PreserveOnly,
    Invalid,
}

/// Normalizes one raw entity NBT compound before attempting to create a live entity.
///
/// `can_create_entity` mirrors Nukkit's Entity.canCreateEntity lookup.
/// `identifier_to_nukkit_id` maps Bedrock identifiers to a registered Nukkit entity ID.
/// `resolve_block_state` resolves named legacy block compounds and vanilla block states
/// to (legacy ID, metadata), using the same registry fallback as Nukkit-MOT.
pub fn normalize_for_nukkit_load<C, I, B>(
    nbt: &mut NbtValue,
    mut can_create_entity: C,
    mut identifier_to_nukkit_id: I,
    mut resolve_block_state: B,
) -> EntityNbtLoadStatus
where
    C: FnMut(&str) -> bool,
    I: FnMut(&str) -> Option<String>,
    B: FnMut(&NbtValue) -> Option<(i32, i32)>,
{
    let NbtValue::Compound(fields) = nbt else {
        return EntityNbtLoadStatus::Invalid;
    };

    let id_status =
        normalize_entity_id(fields, &mut can_create_entity, &mut identifier_to_nukkit_id);
    if id_status != EntityNbtLoadStatus::Loadable {
        return id_status;
    }

    if !normalize_double_vector(fields, "Pos", [0.0; 3], true, true) {
        return EntityNbtLoadStatus::Invalid;
    }
    if !normalize_double_vector(fields, "Motion", [0.0; 3], false, false) {
        return EntityNbtLoadStatus::Invalid;
    }
    if !normalize_rotation(fields) {
        return EntityNbtLoadStatus::Invalid;
    }

    put_base_defaults(fields);
    normalize_entity_specific_fields(fields, &mut resolve_block_state)
}

/// Applies Nukkit-MOT's EntityNbtAdapter.prepareForSave contract.
///
/// The UUID pair is (most-significant bits, least-significant bits). Existing
/// UniqueID values are retained; otherwise UUID bits or the runtime entity ID
/// are used with Nukkit's zero-value fallback.
pub fn prepare_entity_for_save(
    nbt: &mut NbtValue,
    identifier: Option<&str>,
    entity_id: i64,
    uuid_bits: Option<(i64, i64)>,
) -> Option<i64> {
    let NbtValue::Compound(fields) = nbt else {
        return None;
    };

    if let Some(identifier) = identifier {
        set(
            fields,
            "identifier",
            NbtValue::String(identifier.to_owned()),
        );
    }

    if get(fields, "UniqueID").is_some() {
        return Some(get(fields, "UniqueID").and_then(number_as_i64).unwrap_or(0));
    }

    let mut unique_id = match uuid_bits {
        Some((most_significant, least_significant)) => {
            if least_significant != 0 {
                least_significant
            } else if most_significant != 0 {
                most_significant
            } else {
                1
            }
        }
        None => entity_id,
    };
    if unique_id == 0 {
        unique_id = entity_id;
    }
    if unique_id == 0 {
        unique_id = 1;
    }

    set(fields, "UniqueID", NbtValue::Long(unique_id));
    Some(unique_id)
}

fn normalize_entity_id<C, I>(
    fields: &mut Vec<(String, NbtValue)>,
    can_create_entity: &mut C,
    identifier_to_nukkit_id: &mut I,
) -> EntityNbtLoadStatus
where
    C: FnMut(&str) -> bool,
    I: FnMut(&str) -> Option<String>,
{
    if let Some(value) = get(fields, "id") {
        let id = match value {
            NbtValue::String(id) => id.as_str(),
            _ => "",
        };
        return if can_create_entity(id) {
            EntityNbtLoadStatus::Loadable
        } else {
            EntityNbtLoadStatus::PreserveOnly
        };
    }

    let Some(NbtValue::String(identifier)) = get(fields, "identifier") else {
        return EntityNbtLoadStatus::Invalid;
    };
    let identifier = identifier.clone();
    let nukkit_id = identifier_to_nukkit_id(&identifier)
        .or_else(|| can_create_entity(&identifier).then(|| identifier.clone()));
    let Some(nukkit_id) = nukkit_id else {
        return EntityNbtLoadStatus::PreserveOnly;
    };
    set(fields, "id", NbtValue::String(nukkit_id));
    EntityNbtLoadStatus::Loadable
}

fn normalize_double_vector(
    fields: &mut Vec<(String, NbtValue)>,
    name: &str,
    defaults: [f64; 3],
    required: bool,
    coordinate: bool,
) -> bool {
    let mut values = defaults;
    match get(fields, name) {
        None if required => return false,
        None => {}
        Some(NbtValue::List(items)) if items.len() >= 3 => {
            for index in 0..3 {
                let Some(value) = number_as_f64(&items[index]) else {
                    return false;
                };
                if !value.is_finite() || (coordinate && value.abs() > ENTITY_COORDINATES_MAX_VALUE)
                {
                    return false;
                }
                values[index] = value;
            }
        }
        Some(_) => return false,
    }

    set(
        fields,
        name,
        NbtValue::List(values.into_iter().map(NbtValue::Double).collect()),
    );
    true
}

fn normalize_rotation(fields: &mut Vec<(String, NbtValue)>) -> bool {
    let mut values = [0.0f32; 2];
    match get(fields, "Rotation") {
        None => {}
        Some(NbtValue::List(items)) => {
            for index in 0..2 {
                if let Some(item) = items.get(index) {
                    if let Some(value) = number_as_f64(item) {
                        let value = value as f32;
                        values[index] = if value.is_finite() { value } else { 0.0 };
                    }
                }
            }
        }
        Some(_) => return false,
    }

    set(
        fields,
        "Rotation",
        NbtValue::List(values.into_iter().map(NbtValue::Float).collect()),
    );
    true
}

fn put_base_defaults(fields: &mut Vec<(String, NbtValue)>) {
    if !contains_number(fields, "FallDistance") {
        set(fields, "FallDistance", NbtValue::Float(0.0));
    }
    if !contains_number(fields, "Fire") {
        set(fields, "Fire", NbtValue::Short(0));
    }
    if !contains_number(fields, "Air") {
        set(fields, "Air", NbtValue::Short(300));
    }
    if !contains_number(fields, "OnGround") {
        set(fields, "OnGround", NbtValue::Byte(0));
    }
    if !contains_number(fields, "Invulnerable") {
        set(fields, "Invulnerable", NbtValue::Byte(0));
    }
    if !contains_number(fields, "Scale") {
        set(fields, "Scale", NbtValue::Float(1.0));
    }
}

fn normalize_entity_specific_fields<B>(
    fields: &mut Vec<(String, NbtValue)>,
    resolve_block_state: &mut B,
) -> EntityNbtLoadStatus
where
    B: FnMut(&NbtValue) -> Option<(i32, i32)>,
{
    normalize_painting(fields);
    if is_entity(fields, "64", &["Item"]) {
        return if normalize_item_entity(fields) {
            EntityNbtLoadStatus::Loadable
        } else {
            EntityNbtLoadStatus::Invalid
        };
    }
    if is_entity(fields, "69", &["XpOrb"]) {
        return if normalize_xp_orb(fields) {
            EntityNbtLoadStatus::Loadable
        } else {
            EntityNbtLoadStatus::Invalid
        };
    }
    if is_entity(fields, "66", &["FallingSand", "FallingBlock"]) {
        return normalize_falling_block(fields, resolve_block_state);
    }
    EntityNbtLoadStatus::Loadable
}

fn normalize_painting(fields: &mut Vec<(String, NbtValue)>) {
    if is_entity(fields, "83", &["Painting"])
        && !matches!(get(fields, "Motive"), Some(NbtValue::String(_)))
    {
        let motif = match get(fields, "Motif") {
            Some(NbtValue::String(motif)) => Some(motif.clone()),
            _ => None,
        };
        if let Some(motif) = motif {
            set(fields, "Motive", NbtValue::String(motif));
        }
    }
}

fn normalize_item_entity(fields: &mut Vec<(String, NbtValue)>) -> bool {
    let Some(NbtValue::Compound(item)) = get(fields, "Item") else {
        return false;
    };
    if !contains_number(item, "Count") {
        return false;
    }
    put_item_entity_defaults(fields);
    true
}

fn normalize_xp_orb(fields: &mut Vec<(String, NbtValue)>) -> bool {
    let Some(value) = get(fields, "Value").and_then(number_as_i32) else {
        return false;
    };
    if value <= 0 {
        return false;
    }
    put_item_entity_defaults(fields);
    true
}

fn put_item_entity_defaults(fields: &mut Vec<(String, NbtValue)>) {
    if !contains_number(fields, "Health") {
        set(fields, "Health", NbtValue::Short(5));
    }
    if !contains_number(fields, "Age") {
        set(fields, "Age", NbtValue::Short(0));
    }
    if !contains_number(fields, "PickupDelay") {
        set(fields, "PickupDelay", NbtValue::Short(0));
    }
}

fn normalize_falling_block<B>(
    fields: &mut Vec<(String, NbtValue)>,
    resolve_block_state: &mut B,
) -> EntityNbtLoadStatus
where
    B: FnMut(&NbtValue) -> Option<(i32, i32)>,
{
    if normalize_legacy_falling_block_fields(fields) {
        return EntityNbtLoadStatus::Loadable;
    }
    for name in ["Block", "FallingBlock"] {
        if normalize_falling_block_from_compound(fields, name, resolve_block_state) {
            return EntityNbtLoadStatus::Loadable;
        }
    }
    EntityNbtLoadStatus::PreserveOnly
}

fn normalize_legacy_falling_block_fields(fields: &mut Vec<(String, NbtValue)>) -> bool {
    let block_id = if get(fields, "TileID").is_some() {
        get(fields, "TileID").and_then(number_as_i32)
    } else {
        get(fields, "Tile").and_then(number_as_i32)
    };
    let Some(block_id) = block_id else {
        return false;
    };
    let data = match get(fields, "Data") {
        Some(value) => {
            let Some(data) = number_as_i32(value) else {
                return false;
            };
            data as i8
        }
        None => 0,
    };
    put_falling_block_legacy_fields(fields, block_id, data)
}

fn normalize_falling_block_from_compound<B>(
    fields: &mut Vec<(String, NbtValue)>,
    name: &str,
    resolve_block_state: &mut B,
) -> bool
where
    B: FnMut(&NbtValue) -> Option<(i32, i32)>,
{
    let Some(NbtValue::Compound(block)) = get(fields, name) else {
        return false;
    };
    if let Some(block_id) = get(block, "id").and_then(number_as_i32) {
        // Nukkit checks whether "val" is numeric; a present but non-numeric
        // value is treated as absent, so it may still fall back to "Data".
        let data = if let Some(data) = get(block, "val").and_then(number_as_i32) {
            data as i8
        } else if let Some(value) = get(block, "Data") {
            let Some(data) = number_as_i32(value) else {
                return false;
            };
            data as i8
        } else {
            0
        };
        return put_falling_block_legacy_fields(fields, block_id, data);
    }
    let Some((block_id, data)) = resolve_block_state(&NbtValue::Compound(block.clone())) else {
        return false;
    };
    put_falling_block_legacy_fields(fields, block_id, data as i8)
}

fn put_falling_block_legacy_fields(
    fields: &mut Vec<(String, NbtValue)>,
    block_id: i32,
    data: i8,
) -> bool {
    if block_id <= 0 {
        return false;
    }
    set(fields, "TileID", NbtValue::Int(block_id));
    set(fields, "Data", NbtValue::Byte(data));
    true
}

fn is_entity(fields: &[(String, NbtValue)], network_id: &str, legacy_names: &[&str]) -> bool {
    let Some(NbtValue::String(id)) = get(fields, "id") else {
        return false;
    };
    id == network_id || legacy_names.iter().any(|name| id == name)
}

fn contains_number(fields: &[(String, NbtValue)], name: &str) -> bool {
    get(fields, name).is_some_and(is_number)
}

fn is_number(value: &NbtValue) -> bool {
    matches!(
        value,
        NbtValue::Byte(_)
            | NbtValue::Short(_)
            | NbtValue::Int(_)
            | NbtValue::Long(_)
            | NbtValue::Float(_)
            | NbtValue::Double(_)
    )
}

fn number_as_f64(value: &NbtValue) -> Option<f64> {
    match value {
        NbtValue::Byte(value) => Some(f64::from(*value)),
        NbtValue::Short(value) => Some(f64::from(*value)),
        NbtValue::Int(value) => Some(f64::from(*value)),
        NbtValue::Long(value) => Some(*value as f64),
        NbtValue::Float(value) => Some(f64::from(*value)),
        NbtValue::Double(value) => Some(*value),
        _ => None,
    }
}

fn number_as_i64(value: &NbtValue) -> Option<i64> {
    match value {
        NbtValue::Byte(value) => Some(i64::from(*value)),
        NbtValue::Short(value) => Some(i64::from(*value)),
        NbtValue::Int(value) => Some(i64::from(*value)),
        NbtValue::Long(value) => Some(*value),
        NbtValue::Float(value) => Some(*value as i64),
        NbtValue::Double(value) => Some(*value as i64),
        _ => None,
    }
}

fn number_as_i32(value: &NbtValue) -> Option<i32> {
    match value {
        NbtValue::Byte(value) => Some(i32::from(*value)),
        NbtValue::Short(value) => Some(i32::from(*value)),
        NbtValue::Int(value) => Some(*value),
        NbtValue::Long(value) => Some(*value as i32),
        NbtValue::Float(value) => Some(*value as i32),
        NbtValue::Double(value) => Some(*value as i32),
        _ => None,
    }
}

fn get<'a>(fields: &'a [(String, NbtValue)], name: &str) -> Option<&'a NbtValue> {
    fields
        .iter()
        .find(|(key, _)| key == name)
        .map(|(_, value)| value)
}

fn set(fields: &mut Vec<(String, NbtValue)>, name: &str, value: NbtValue) {
    if let Some((_, current)) = fields.iter_mut().find(|(key, _)| key == name) {
        *current = value;
    } else {
        fields.push((name.to_owned(), value));
    }
}

/// Result of applying Nukkit-MOT's modern-actor/legacy-entity fallback rules.
#[derive(Debug, Clone, PartialEq)]
pub struct EntityLoadSnapshot {
    /// NBT compounds that can be instantiated as live Nukkit entities.
    pub loadable_entities: Vec<NbtValue>,
    /// Modern actor records that must be preserved byte-for-byte.
    pub preserved_actors: Vec<crate::world_storage::ActorRecord>,
}

/// Decodes and normalizes persisted entities using Nukkit-MOT's EntitySerializer rules.
///
/// When modern actor storage is absent, only valid legacy entities are loaded.
/// When modern storage exists, un-loadable or malformed actor records are retained
/// byte-for-byte. If modern storage yields no loadable entities, valid legacy records
/// are used as a fallback while preserved modern actor records remain attached.
pub fn prepare_chunk_entities<C, I, B>(
    actor_records: Option<Vec<crate::world_storage::ActorRecord>>,
    legacy_entities: &[NbtValue],
    mut can_create_entity: C,
    mut identifier_to_nukkit_id: I,
    mut resolve_block_state: B,
) -> EntityLoadSnapshot
where
    C: FnMut(&str) -> bool,
    I: FnMut(&str) -> Option<String>,
    B: FnMut(&NbtValue) -> Option<(i32, i32)>,
{
    let Some(actor_records) = actor_records else {
        return EntityLoadSnapshot {
            loadable_entities: normalize_legacy_entities(
                legacy_entities,
                &mut can_create_entity,
                &mut identifier_to_nukkit_id,
                &mut resolve_block_state,
            ),
            preserved_actors: Vec::new(),
        };
    };

    let mut loadable_entities = Vec::new();
    let mut preserved_actors = Vec::new();
    for record in actor_records {
        let decoded = crate::nbt::decode_root(&record.raw_nbt);
        let Ok((_, mut nbt)) = decoded else {
            preserved_actors.push(record);
            continue;
        };

        match normalize_for_nukkit_load(
            &mut nbt,
            &mut can_create_entity,
            &mut identifier_to_nukkit_id,
            &mut resolve_block_state,
        ) {
            EntityNbtLoadStatus::Loadable => loadable_entities.push(nbt),
            EntityNbtLoadStatus::PreserveOnly | EntityNbtLoadStatus::Invalid => {
                preserved_actors.push(record);
            }
        }
    }

    if loadable_entities.is_empty() {
        let legacy_loadable = normalize_legacy_entities(
            legacy_entities,
            &mut can_create_entity,
            &mut identifier_to_nukkit_id,
            &mut resolve_block_state,
        );
        if !legacy_loadable.is_empty() {
            loadable_entities = legacy_loadable;
        }
    }

    EntityLoadSnapshot {
        loadable_entities,
        preserved_actors,
    }
}

fn normalize_legacy_entities<C, I, B>(
    entities: &[NbtValue],
    can_create_entity: &mut C,
    identifier_to_nukkit_id: &mut I,
    resolve_block_state: &mut B,
) -> Vec<NbtValue>
where
    C: FnMut(&str) -> bool,
    I: FnMut(&str) -> Option<String>,
    B: FnMut(&NbtValue) -> Option<(i32, i32)>,
{
    let mut loadable = Vec::new();
    for entity in entities {
        let mut entity = entity.clone();
        if normalize_for_nukkit_load(
            &mut entity,
            &mut *can_create_entity,
            &mut *identifier_to_nukkit_id,
            &mut *resolve_block_state,
        ) == EntityNbtLoadStatus::Loadable
        {
            loadable.push(entity);
        }
    }
    loadable
}

#[cfg(test)]
mod tests {
    use super::*;

    fn base_entity(id: &str) -> NbtValue {
        NbtValue::Compound(vec![
            ("id".into(), NbtValue::String(id.into())),
            (
                "Pos".into(),
                NbtValue::List(vec![
                    NbtValue::Int(12),
                    NbtValue::Double(64.5),
                    NbtValue::Float(-3.0),
                ]),
            ),
        ])
    }

    fn serializable_entity(id: &str) -> NbtValue {
        NbtValue::Compound(vec![
            ("id".into(), NbtValue::String(id.into())),
            (
                "Pos".into(),
                NbtValue::List(vec![
                    NbtValue::Double(12.0),
                    NbtValue::Double(64.5),
                    NbtValue::Double(-3.0),
                ]),
            ),
        ])
    }

    #[test]
    fn prepare_for_save_preserves_existing_unique_id_and_sets_identifier() {
        let mut entity = NbtValue::Compound(vec![("UniqueID".into(), NbtValue::Long(44))]);
        assert_eq!(
            prepare_entity_for_save(&mut entity, Some("minecraft:pig"), 99, Some((11, 22)),),
            Some(44)
        );
        let NbtValue::Compound(fields) = entity else {
            panic!("compound expected");
        };
        assert_eq!(
            get(&fields, "identifier"),
            Some(&NbtValue::String("minecraft:pig".into()))
        );
        assert_eq!(get(&fields, "UniqueID"), Some(&NbtValue::Long(44)));
    }

    #[test]
    fn prepare_for_save_uses_uuid_low_bits_then_high_bits() {
        let mut low = NbtValue::Compound(Vec::new());
        assert_eq!(
            prepare_entity_for_save(&mut low, None, 7, Some((12, 34))),
            Some(34)
        );
        let NbtValue::Compound(low_fields) = low else {
            panic!("compound expected");
        };
        assert_eq!(get(&low_fields, "UniqueID"), Some(&NbtValue::Long(34)));

        let mut high = NbtValue::Compound(Vec::new());
        assert_eq!(
            prepare_entity_for_save(&mut high, None, 7, Some((56, 0))),
            Some(56)
        );
        let NbtValue::Compound(high_fields) = high else {
            panic!("compound expected");
        };
        assert_eq!(get(&high_fields, "UniqueID"), Some(&NbtValue::Long(56)));
    }

    #[test]
    fn prepare_for_save_uses_nukkit_uuid_fallback_and_runtime_id() {
        let mut zero_uuid = NbtValue::Compound(Vec::new());
        assert_eq!(
            prepare_entity_for_save(&mut zero_uuid, None, 77, Some((0, 0))),
            Some(1)
        );
        let mut runtime = NbtValue::Compound(Vec::new());
        assert_eq!(
            prepare_entity_for_save(&mut runtime, None, 77, None),
            Some(77)
        );
        let mut one = NbtValue::Compound(Vec::new());
        assert_eq!(prepare_entity_for_save(&mut one, None, 0, None), Some(1));
    }

    #[test]
    fn normalizes_identifier_vectors_and_base_defaults() {
        let mut entity = NbtValue::Compound(vec![
            (
                "identifier".into(),
                NbtValue::String("minecraft:pig".into()),
            ),
            (
                "Pos".into(),
                NbtValue::List(vec![
                    NbtValue::Int(12),
                    NbtValue::Double(64.5),
                    NbtValue::Float(-3.0),
                ]),
            ),
        ]);
        let status = normalize_for_nukkit_load(
            &mut entity,
            |id| id == "Pig",
            |identifier| (identifier == "minecraft:pig").then(|| "Pig".to_owned()),
            |_| None,
        );
        assert_eq!(status, EntityNbtLoadStatus::Loadable);
        let NbtValue::Compound(fields) = entity else {
            panic!("compound expected");
        };
        assert_eq!(get(&fields, "id"), Some(&NbtValue::String("Pig".into())));
        assert_eq!(
            get(&fields, "Pos"),
            Some(&NbtValue::List(vec![
                NbtValue::Double(12.0),
                NbtValue::Double(64.5),
                NbtValue::Double(-3.0),
            ]))
        );
        assert_eq!(
            get(&fields, "Motion"),
            Some(&NbtValue::List(vec![
                NbtValue::Double(0.0),
                NbtValue::Double(0.0),
                NbtValue::Double(0.0),
            ]))
        );
        assert_eq!(get(&fields, "Air"), Some(&NbtValue::Short(300)));
        assert_eq!(get(&fields, "OnGround"), Some(&NbtValue::Byte(0)));
        assert_eq!(
            get(&fields, "Rotation"),
            Some(&NbtValue::List(vec![
                NbtValue::Float(0.0),
                NbtValue::Float(0.0),
            ]))
        );
    }

    #[test]
    fn accepts_identifier_when_nukkit_can_create_it_without_runtime_mapping() {
        let mut entity = NbtValue::Compound(vec![
            (
                "identifier".into(),
                NbtValue::String("custom:registered_entity".into()),
            ),
            (
                "Pos".into(),
                NbtValue::List(vec![
                    NbtValue::Double(1.0),
                    NbtValue::Double(2.0),
                    NbtValue::Double(3.0),
                ]),
            ),
        ]);
        assert_eq!(
            normalize_for_nukkit_load(
                &mut entity,
                |id| id == "custom:registered_entity",
                |_| None,
                |_| None,
            ),
            EntityNbtLoadStatus::Loadable
        );
        let NbtValue::Compound(fields) = entity else {
            panic!("compound expected");
        };
        assert_eq!(
            get(&fields, "id"),
            Some(&NbtValue::String("custom:registered_entity".into()))
        );
    }

    #[test]
    fn preserves_unknown_entity_ids_without_rewriting_them() {
        let mut entity = base_entity("missing:plugin_entity");
        let status = normalize_for_nukkit_load(&mut entity, |_| false, |_| None, |_| None);
        assert_eq!(status, EntityNbtLoadStatus::PreserveOnly);
        let NbtValue::Compound(fields) = entity else {
            panic!("compound expected");
        };
        assert_eq!(
            get(&fields, "id"),
            Some(&NbtValue::String("missing:plugin_entity".into()))
        );
        assert!(get(&fields, "Motion").is_none());
    }

    #[test]
    fn drops_entities_with_missing_or_invalid_position() {
        let mut missing_pos =
            NbtValue::Compound(vec![("id".into(), NbtValue::String("Pig".into()))]);
        assert_eq!(
            normalize_for_nukkit_load(&mut missing_pos, |_| true, |_| None, |_| None),
            EntityNbtLoadStatus::Invalid
        );

        let mut bad_pos = base_entity("Pig");
        if let NbtValue::Compound(fields) = &mut bad_pos {
            set(fields, "Pos", NbtValue::List(vec![NbtValue::Int(1)]));
        }
        assert_eq!(
            normalize_for_nukkit_load(&mut bad_pos, |_| true, |_| None, |_| None),
            EntityNbtLoadStatus::Invalid
        );
    }

    #[test]
    fn painting_motif_replaces_a_non_string_motive() {
        let mut painting = NbtValue::Compound(vec![
            ("id".into(), NbtValue::String("83".into())),
            (
                "Pos".into(),
                NbtValue::List(vec![
                    NbtValue::Double(1.0),
                    NbtValue::Double(2.0),
                    NbtValue::Double(3.0),
                ]),
            ),
            ("Motive".into(), NbtValue::Int(5)),
            ("Motif".into(), NbtValue::String("Kebab".into())),
        ]);
        assert_eq!(
            normalize_for_nukkit_load(&mut painting, |id| id == "83", |_| None, |_| None),
            EntityNbtLoadStatus::Loadable
        );
        let NbtValue::Compound(fields) = painting else {
            panic!("compound expected");
        };
        assert_eq!(
            get(&fields, "Motive"),
            Some(&NbtValue::String("Kebab".into()))
        );
    }

    #[test]
    fn normalizes_item_entity_required_fields_and_defaults() {
        let mut entity = NbtValue::Compound(vec![
            ("id".into(), NbtValue::String("64".into())),
            (
                "Pos".into(),
                NbtValue::List(vec![
                    NbtValue::Double(1.0),
                    NbtValue::Double(2.0),
                    NbtValue::Double(3.0),
                ]),
            ),
            (
                "Item".into(),
                NbtValue::Compound(vec![("Count".into(), NbtValue::Byte(1))]),
            ),
        ]);
        assert_eq!(
            normalize_for_nukkit_load(&mut entity, |id| id == "64", |_| None, |_| None),
            EntityNbtLoadStatus::Loadable
        );
        let NbtValue::Compound(fields) = entity else {
            panic!("compound expected");
        };
        assert_eq!(get(&fields, "Health"), Some(&NbtValue::Short(5)));
        assert_eq!(get(&fields, "Age"), Some(&NbtValue::Short(0)));
        assert_eq!(get(&fields, "PickupDelay"), Some(&NbtValue::Short(0)));
    }

    #[test]
    fn loads_modern_actor_nbt_and_preserves_unloadable_records() {
        let loadable = crate::nbt::encode_root("", &serializable_entity("Pig")).unwrap();
        let preserved = vec![0xde, 0xad, 0xbe, 0xef];
        let records = vec![
            crate::world_storage::ActorRecord {
                storage_key: [1; 8],
                raw_nbt: loadable,
            },
            crate::world_storage::ActorRecord {
                storage_key: [2; 8],
                raw_nbt: preserved.clone(),
            },
        ];

        let result =
            prepare_chunk_entities(Some(records), &[], |id| id == "Pig", |_| None, |_| None);
        assert_eq!(result.loadable_entities.len(), 1);
        let NbtValue::Compound(fields) = &result.loadable_entities[0] else {
            panic!("compound expected");
        };
        assert_eq!(get(fields, "id"), Some(&NbtValue::String("Pig".into())));
        assert!(get(fields, "Motion").is_some());
        assert_eq!(result.preserved_actors.len(), 1);
        assert_eq!(result.preserved_actors[0].storage_key, [2; 8]);
        assert_eq!(result.preserved_actors[0].raw_nbt, preserved);
    }

    #[test]
    fn falls_back_to_legacy_entities_when_modern_records_are_not_loadable() {
        let modern =
            crate::nbt::encode_root("", &serializable_entity("removed:plugin_entity")).unwrap();
        let modern_record = crate::world_storage::ActorRecord {
            storage_key: [9; 8],
            raw_nbt: modern,
        };
        let legacy = serializable_entity("Pig");

        let result = prepare_chunk_entities(
            Some(vec![modern_record]),
            std::slice::from_ref(&legacy),
            |id| id == "Pig",
            |_| None,
            |_| None,
        );
        assert_eq!(result.loadable_entities.len(), 1);
        let NbtValue::Compound(fields) = &result.loadable_entities[0] else {
            panic!("compound expected");
        };
        assert_eq!(get(fields, "id"), Some(&NbtValue::String("Pig".into())));
        assert_eq!(result.preserved_actors.len(), 1);
        assert_eq!(result.preserved_actors[0].storage_key, [9; 8]);
    }

    #[test]
    fn uses_legacy_entities_when_modern_storage_is_absent() {
        let legacy = base_entity("Pig");
        let result = prepare_chunk_entities(
            None,
            std::slice::from_ref(&legacy),
            |id| id == "Pig",
            |_| None,
            |_| None,
        );
        assert_eq!(result.loadable_entities.len(), 1);
        let NbtValue::Compound(fields) = &result.loadable_entities[0] else {
            panic!("compound expected");
        };
        assert_eq!(get(fields, "id"), Some(&NbtValue::String("Pig".into())));
        assert!(result.preserved_actors.is_empty());
    }

    #[test]
    fn resolves_named_legacy_falling_block_compounds() {
        let mut falling = NbtValue::Compound(vec![
            ("id".into(), NbtValue::String("66".into())),
            (
                "Pos".into(),
                NbtValue::List(vec![
                    NbtValue::Double(1.0),
                    NbtValue::Double(2.0),
                    NbtValue::Double(3.0),
                ]),
            ),
            (
                "Block".into(),
                NbtValue::Compound(vec![
                    ("name".into(), NbtValue::String("minecraft:stone".into())),
                    ("val".into(), NbtValue::Short(2)),
                ]),
            ),
        ]);
        assert_eq!(
            normalize_for_nukkit_load(
                &mut falling,
                |id| id == "66",
                |_| None,
                |block| {
                    let NbtValue::Compound(fields) = block else {
                        return None;
                    };
                    (get(fields, "name") == Some(&NbtValue::String("minecraft:stone".into())))
                        .then_some((1, 2))
                },
            ),
            EntityNbtLoadStatus::Loadable
        );
        let NbtValue::Compound(fields) = falling else {
            panic!("compound expected");
        };
        assert_eq!(get(&fields, "TileID"), Some(&NbtValue::Int(1)));
        assert_eq!(get(&fields, "Data"), Some(&NbtValue::Byte(2)));
    }

    #[test]
    fn falling_block_numeric_legacy_tag_uses_data_when_val_is_not_numeric() {
        let mut falling = NbtValue::Compound(vec![
            ("id".into(), NbtValue::String("66".into())),
            (
                "Pos".into(),
                NbtValue::List(vec![
                    NbtValue::Double(1.0),
                    NbtValue::Double(2.0),
                    NbtValue::Double(3.0),
                ]),
            ),
            (
                "Block".into(),
                NbtValue::Compound(vec![
                    ("id".into(), NbtValue::Int(1)),
                    ("val".into(), NbtValue::String("not numeric".into())),
                    ("Data".into(), NbtValue::Byte(3)),
                ]),
            ),
        ]);
        assert_eq!(
            normalize_for_nukkit_load(&mut falling, |id| id == "66", |_| None, |_| None),
            EntityNbtLoadStatus::Loadable
        );
        let NbtValue::Compound(fields) = falling else {
            panic!("compound expected");
        };
        assert_eq!(get(&fields, "TileID"), Some(&NbtValue::Int(1)));
        assert_eq!(get(&fields, "Data"), Some(&NbtValue::Byte(3)));
    }

    #[test]
    fn rejects_invalid_xp_orbs_and_preserves_unresolved_falling_blocks() {
        let mut orb = NbtValue::Compound(vec![
            ("id".into(), NbtValue::String("69".into())),
            (
                "Pos".into(),
                NbtValue::List(vec![
                    NbtValue::Double(0.0),
                    NbtValue::Double(0.0),
                    NbtValue::Double(0.0),
                ]),
            ),
            ("Value".into(), NbtValue::Int(0)),
        ]);
        assert_eq!(
            normalize_for_nukkit_load(&mut orb, |id| id == "69", |_| None, |_| None),
            EntityNbtLoadStatus::Invalid
        );

        let mut falling = NbtValue::Compound(vec![
            ("id".into(), NbtValue::String("66".into())),
            (
                "Pos".into(),
                NbtValue::List(vec![
                    NbtValue::Double(0.0),
                    NbtValue::Double(0.0),
                    NbtValue::Double(0.0),
                ]),
            ),
        ]);
        assert_eq!(
            normalize_for_nukkit_load(&mut falling, |id| id == "66", |_| None, |_| None),
            EntityNbtLoadStatus::PreserveOnly
        );
    }
}
