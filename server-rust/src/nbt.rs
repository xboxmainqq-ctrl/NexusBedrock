//! Little-endian Bedrock NBT codec.
//! The codec is deliberately independent from block-state mapping and LevelDB I/O.

const MAX_NBT_BYTES: usize = 8 * 1024 * 1024;
const MAX_NBT_DEPTH: usize = 64;
const MAX_COLLECTION_ITEMS: usize = 262_144;

#[derive(Debug, Clone, PartialEq)]
pub enum NbtValue {
    Byte(i8),
    Short(i16),
    Int(i32),
    Long(i64),
    Float(f32),
    Double(f64),
    ByteArray(Vec<i8>),
    String(String),
    List(Vec<NbtValue>),
    Compound(Vec<(String, NbtValue)>),
    IntArray(Vec<i32>),
    LongArray(Vec<i64>),
}

impl NbtValue {
    fn tag_id(&self) -> u8 {
        match self {
            Self::Byte(_) => 1,
            Self::Short(_) => 2,
            Self::Int(_) => 3,
            Self::Long(_) => 4,
            Self::Float(_) => 5,
            Self::Double(_) => 6,
            Self::ByteArray(_) => 7,
            Self::String(_) => 8,
            Self::List(_) => 9,
            Self::Compound(_) => 10,
            Self::IntArray(_) => 11,
            Self::LongArray(_) => 12,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum NbtError {
    UnexpectedEof,
    InvalidTag(u8),
    InvalidUtf8,
    LengthLimit,
    DepthLimit,
    MixedListTypes,
    TrailingBytes,
    RootMustBeCompound,
}

pub fn encode_root(name: &str, value: &NbtValue) -> Result<Vec<u8>, NbtError> {
    if !matches!(value, NbtValue::Compound(_)) {
        return Err(NbtError::RootMustBeCompound);
    }
    let mut out = Vec::new();
    out.push(value.tag_id());
    write_string(&mut out, name)?;
    write_payload(&mut out, value, 0)?;
    if out.len() > MAX_NBT_BYTES {
        return Err(NbtError::LengthLimit);
    }
    Ok(out)
}

pub fn decode_root(bytes: &[u8]) -> Result<(String, NbtValue), NbtError> {
    let (name, value, consumed) = decode_root_prefix(bytes)?;
    if consumed != bytes.len() {
        return Err(NbtError::TrailingBytes);
    }
    Ok((name, value))
}

/// Decodes one named-root compound from the start of a larger byte stream.
/// Returns the number of bytes consumed, allowing consecutive NBT palette entries.
pub fn decode_root_prefix(bytes: &[u8]) -> Result<(String, NbtValue, usize), NbtError> {
    if bytes.len() > MAX_NBT_BYTES {
        return Err(NbtError::LengthLimit);
    }
    let mut cursor = Cursor { bytes, offset: 0 };
    let tag = cursor.read_u8()?;
    if tag != 10 {
        return Err(NbtError::RootMustBeCompound);
    }
    let name = cursor.read_string()?;
    let value = cursor.read_payload(tag, 0)?;
    Ok((name, value, cursor.offset))
}

fn write_string(out: &mut Vec<u8>, value: &str) -> Result<(), NbtError> {
    let bytes = value.as_bytes();
    let len = u16::try_from(bytes.len()).map_err(|_| NbtError::LengthLimit)?;
    out.extend_from_slice(&len.to_le_bytes());
    out.extend_from_slice(bytes);
    Ok(())
}

fn write_payload(out: &mut Vec<u8>, value: &NbtValue, depth: usize) -> Result<(), NbtError> {
    if depth > MAX_NBT_DEPTH || out.len() > MAX_NBT_BYTES {
        return Err(if depth > MAX_NBT_DEPTH {
            NbtError::DepthLimit
        } else {
            NbtError::LengthLimit
        });
    }
    match value {
        NbtValue::Byte(v) => out.push(*v as u8),
        NbtValue::Short(v) => out.extend_from_slice(&v.to_le_bytes()),
        NbtValue::Int(v) => out.extend_from_slice(&v.to_le_bytes()),
        NbtValue::Long(v) => out.extend_from_slice(&v.to_le_bytes()),
        NbtValue::Float(v) => out.extend_from_slice(&v.to_le_bytes()),
        NbtValue::Double(v) => out.extend_from_slice(&v.to_le_bytes()),
        NbtValue::ByteArray(values) => {
            write_len(out, values.len())?;
            out.extend(values.iter().map(|v| *v as u8));
        }
        NbtValue::String(v) => write_string(out, v)?,
        NbtValue::List(values) => {
            if values.len() > MAX_COLLECTION_ITEMS {
                return Err(NbtError::LengthLimit);
            }
            let element_type = values.first().map_or(0, NbtValue::tag_id);
            if values.iter().any(|value| value.tag_id() != element_type) {
                return Err(NbtError::MixedListTypes);
            }
            out.push(element_type);
            write_len(out, values.len())?;
            for value in values {
                write_payload(out, value, depth + 1)?;
            }
        }
        NbtValue::Compound(entries) => {
            if entries.len() > MAX_COLLECTION_ITEMS {
                return Err(NbtError::LengthLimit);
            }
            for (name, value) in entries {
                out.push(value.tag_id());
                write_string(out, name)?;
                write_payload(out, value, depth + 1)?;
            }
            out.push(0);
        }
        NbtValue::IntArray(values) => {
            write_len(out, values.len())?;
            for value in values {
                out.extend_from_slice(&value.to_le_bytes());
            }
        }
        NbtValue::LongArray(values) => {
            write_len(out, values.len())?;
            for value in values {
                out.extend_from_slice(&value.to_le_bytes());
            }
        }
    }
    if out.len() > MAX_NBT_BYTES {
        return Err(NbtError::LengthLimit);
    }
    Ok(())
}

fn write_len(out: &mut Vec<u8>, len: usize) -> Result<(), NbtError> {
    if len > MAX_COLLECTION_ITEMS {
        return Err(NbtError::LengthLimit);
    }
    let len = i32::try_from(len).map_err(|_| NbtError::LengthLimit)?;
    out.extend_from_slice(&len.to_le_bytes());
    Ok(())
}

struct Cursor<'a> {
    bytes: &'a [u8],
    offset: usize,
}

impl<'a> Cursor<'a> {
    fn take(&mut self, len: usize) -> Result<&'a [u8], NbtError> {
        let end = self.offset.checked_add(len).ok_or(NbtError::LengthLimit)?;
        let slice = self
            .bytes
            .get(self.offset..end)
            .ok_or(NbtError::UnexpectedEof)?;
        self.offset = end;
        Ok(slice)
    }

    fn read_u8(&mut self) -> Result<u8, NbtError> {
        Ok(self.take(1)?[0])
    }
    fn read_i16(&mut self) -> Result<i16, NbtError> {
        Ok(i16::from_le_bytes(self.take(2)?.try_into().unwrap()))
    }
    fn read_i32(&mut self) -> Result<i32, NbtError> {
        Ok(i32::from_le_bytes(self.take(4)?.try_into().unwrap()))
    }
    fn read_i64(&mut self) -> Result<i64, NbtError> {
        Ok(i64::from_le_bytes(self.take(8)?.try_into().unwrap()))
    }

    fn read_len(&mut self) -> Result<usize, NbtError> {
        let len = self.read_i32()?;
        if len < 0 || len as usize > MAX_COLLECTION_ITEMS {
            return Err(NbtError::LengthLimit);
        }
        Ok(len as usize)
    }

    fn read_string(&mut self) -> Result<String, NbtError> {
        let len = u16::from_le_bytes(self.take(2)?.try_into().unwrap()) as usize;
        String::from_utf8(self.take(len)?.to_vec()).map_err(|_| NbtError::InvalidUtf8)
    }

    fn read_payload(&mut self, tag: u8, depth: usize) -> Result<NbtValue, NbtError> {
        if depth > MAX_NBT_DEPTH {
            return Err(NbtError::DepthLimit);
        }
        Ok(match tag {
            1 => NbtValue::Byte(self.read_u8()? as i8),
            2 => NbtValue::Short(self.read_i16()?),
            3 => NbtValue::Int(self.read_i32()?),
            4 => NbtValue::Long(self.read_i64()?),
            5 => NbtValue::Float(f32::from_le_bytes(self.take(4)?.try_into().unwrap())),
            6 => NbtValue::Double(f64::from_le_bytes(self.take(8)?.try_into().unwrap())),
            7 => {
                let len = self.read_len()?;
                NbtValue::ByteArray(self.take(len)?.iter().map(|v| *v as i8).collect())
            }
            8 => NbtValue::String(self.read_string()?),
            9 => {
                let element_type = self.read_u8()?;
                let len = self.read_len()?;
                if element_type == 0 && len != 0 {
                    return Err(NbtError::InvalidTag(element_type));
                }
                let mut values = Vec::with_capacity(len);
                for _ in 0..len {
                    values.push(self.read_payload(element_type, depth + 1)?);
                }
                NbtValue::List(values)
            }
            10 => {
                let mut entries = Vec::new();
                loop {
                    let child_tag = self.read_u8()?;
                    if child_tag == 0 {
                        break;
                    }
                    let name = self.read_string()?;
                    let value = self.read_payload(child_tag, depth + 1)?;
                    entries.push((name, value));
                    if entries.len() > MAX_COLLECTION_ITEMS {
                        return Err(NbtError::LengthLimit);
                    }
                }
                NbtValue::Compound(entries)
            }
            11 => {
                let len = self.read_len()?;
                let mut values = Vec::with_capacity(len);
                for _ in 0..len {
                    values.push(self.read_i32()?);
                }
                NbtValue::IntArray(values)
            }
            12 => {
                let len = self.read_len()?;
                let mut values = Vec::with_capacity(len);
                for _ in 0..len {
                    values.push(self.read_i64()?);
                }
                NbtValue::LongArray(values)
            }
            other => return Err(NbtError::InvalidTag(other)),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn little_endian_compound_roundtrips() {
        let root = NbtValue::Compound(vec![
            ("name".into(), NbtValue::String("minecraft:stone".into())),
            ("count".into(), NbtValue::Int(4096)),
            ("enabled".into(), NbtValue::Byte(1)),
            (
                "values".into(),
                NbtValue::List(vec![NbtValue::Short(-2), NbtValue::Short(300)]),
            ),
        ]);
        let encoded = encode_root("", &root).unwrap();
        assert_eq!(&encoded[..3], &[10, 0, 0]);
        let decoded = decode_root(&encoded).unwrap();
        assert_eq!(decoded, ("".into(), root));
    }

    #[test]
    fn rejects_mixed_lists_and_trailing_data() {
        let mixed = NbtValue::Compound(vec![(
            "bad".into(),
            NbtValue::List(vec![NbtValue::Int(1), NbtValue::String("x".into())]),
        )]);
        assert_eq!(encode_root("", &mixed), Err(NbtError::MixedListTypes));

        let mut valid = encode_root("", &NbtValue::Compound(vec![])).unwrap();
        valid.push(1);
        assert_eq!(decode_root(&valid), Err(NbtError::TrailingBytes));
    }

    #[test]
    fn rejects_non_compound_root() {
        assert_eq!(
            encode_root("", &NbtValue::Int(1)),
            Err(NbtError::RootMustBeCompound)
        );
    }
}
