//! Nukkit-MOT-style 16x16x16 chunk section with two paletted block layers.
//!
//! Cell ordering follows StateBlockStorage.elementIndex: (x << 8) | (z << 4) | y.

use crate::palette::{PalettedStorage, PaletteError, SECTION_BLOCK_COUNT};

pub const SECTION_EDGE: u8 = 16;
pub const SECTION_LAYER_COUNT: usize = 2;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ChunkSectionError {
    InvalidPosition,
    Palette(PaletteError),
}

impl std::fmt::Display for ChunkSectionError {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::InvalidPosition => formatter.write_str("chunk section position or layer is invalid"),
            Self::Palette(error) => write!(formatter, "chunk section palette error: {error:?}"),
        }
    }
}

impl std::error::Error for ChunkSectionError {}

impl From<PaletteError> for ChunkSectionError {
    fn from(error: PaletteError) -> Self {
        Self::Palette(error)
    }
}

/// One vertical section of a Bedrock chunk, containing block layers 0 and 1.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ChunkSection {
    section_y: i8,
    layers: [PalettedStorage; SECTION_LAYER_COUNT],
}

impl ChunkSection {
    pub fn new(section_y: i8) -> Self {
        Self {
            section_y,
            layers: std::array::from_fn(|_| PalettedStorage::default()),
        }
    }

    pub fn section_y(&self) -> i8 {
        self.section_y
    }

    pub fn layers(&self) -> &[PalettedStorage; SECTION_LAYER_COUNT] {
        &self.layers
    }

    pub fn get_block(
        &self,
        x: u8,
        y: u8,
        z: u8,
        layer: u8,
    ) -> Result<u32, ChunkSectionError> {
        let index = Self::element_index(x, y, z, layer)?;
        Ok(self.layers[layer as usize].get(index)?)
    }

    /// Returns true only when the runtime state changed.
    pub fn set_block(
        &mut self,
        x: u8,
        y: u8,
        z: u8,
        layer: u8,
        runtime_id: u32,
    ) -> Result<bool, ChunkSectionError> {
        let index = Self::element_index(x, y, z, layer)?;
        let storage = &mut self.layers[layer as usize];
        if storage.get(index)? == runtime_id {
            return Ok(false);
        }
        storage.set(index, runtime_id)?;
        Ok(true)
    }

    pub fn non_air_block_count(&self, layer: u8) -> Result<usize, ChunkSectionError> {
        if usize::from(layer) >= SECTION_LAYER_COUNT {
            return Err(ChunkSectionError::InvalidPosition);
        }
        let storage = &self.layers[layer as usize];
        let mut count = 0;
        for index in 0..SECTION_BLOCK_COUNT {
            if storage.get(index)? != 0 {
                count += 1;
            }
        }
        Ok(count)
    }

    /// Nukkit-MOT StateBlockStorage index layout: x, then z, then y.
    pub fn element_index(
        x: u8,
        y: u8,
        z: u8,
        layer: u8,
    ) -> Result<usize, ChunkSectionError> {
        if x >= SECTION_EDGE || y >= SECTION_EDGE || z >= SECTION_EDGE
            || usize::from(layer) >= SECTION_LAYER_COUNT
        {
            return Err(ChunkSectionError::InvalidPosition);
        }
        Ok((usize::from(x) << 8) | (usize::from(z) << 4) | usize::from(y))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn uses_nukkit_state_block_storage_cell_order() {
        assert_eq!(ChunkSection::element_index(0, 0, 0, 0), Ok(0));
        assert_eq!(ChunkSection::element_index(1, 0, 0, 0), Ok(256));
        assert_eq!(ChunkSection::element_index(0, 0, 1, 0), Ok(16));
        assert_eq!(ChunkSection::element_index(0, 1, 0, 0), Ok(1));
        assert_eq!(ChunkSection::element_index(15, 15, 15, 0), Ok(4095));
    }

    #[test]
    fn stores_both_block_layers_and_tracks_changes() {
        let mut section = ChunkSection::new(-4);
        assert_eq!(section.section_y(), -4);
        assert!(section.set_block(2, 7, 3, 0, 5).unwrap());
        assert!(!section.set_block(2, 7, 3, 0, 5).unwrap());
        assert!(section.set_block(2, 7, 3, 1, 9).unwrap());
        assert_eq!(section.get_block(2, 7, 3, 0).unwrap(), 5);
        assert_eq!(section.get_block(2, 7, 3, 1).unwrap(), 9);
        assert_eq!(section.non_air_block_count(0).unwrap(), 1);
        assert_eq!(section.non_air_block_count(1).unwrap(), 1);
    }

    #[test]
    fn rejects_coordinates_outside_a_section() {
        assert_eq!(
            ChunkSection::element_index(16, 0, 0, 0),
            Err(ChunkSectionError::InvalidPosition)
        );
        assert_eq!(
            ChunkSection::element_index(0, 16, 0, 0),
            Err(ChunkSectionError::InvalidPosition)
        );
        assert_eq!(
            ChunkSection::element_index(0, 0, 0, 2),
            Err(ChunkSectionError::InvalidPosition)
        );
    }
}
