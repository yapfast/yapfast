use crate::core::Size;
use crate::image::atlas::allocator;

#[derive(Debug)]
pub enum Allocation {
    Partial {
        layer: usize,
        region: allocator::Region,
        atlas_size: u32,
    },
    Full {
        layer: usize,
        size: u32,
    },
    Texture(Size<u32>, bool),
}

impl Allocation {
    pub fn position(&self) -> (u32, u32) {
        match self {
            Allocation::Partial { region, .. } => region.position(),
            Allocation::Full { .. } | Allocation::Texture(..) => (0, 0),
        }
    }

    pub fn size(&self) -> Size<u32> {
        match self {
            Allocation::Partial { region, .. } => region.size(),
            Allocation::Full { size, .. } => Size::new(*size, *size),
            Allocation::Texture(size, _) => *size,
        }
    }

    pub fn padding(&self) -> Size<u32> {
        match self {
            Allocation::Partial { region, .. } => region.padding(),
            Allocation::Full { .. } | Allocation::Texture(..) => Size::new(0, 0),
        }
    }

    pub fn layer(&self) -> usize {
        match self {
            Allocation::Partial { layer, .. } => *layer,
            Allocation::Full { layer, .. } => *layer,
            Allocation::Texture(_, false) => 0,
            // The image shader uses -1 for the packed YUV texture.
            Allocation::Texture(_, true) => u32::MAX as usize,
        }
    }

    pub fn texture_size(&self) -> Size<u32> {
        match self {
            Allocation::Partial { atlas_size, .. } => Size::new(*atlas_size, *atlas_size),
            Allocation::Full { size, .. } => Size::new(*size, *size),
            Allocation::Texture(size, _) => *size,
        }
    }
}
