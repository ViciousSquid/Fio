//! How much graphics memory Fio has, and who says so: the one count that is
//! shown (the System Monitor's line). Of textures alone the one count is
//! `Textures::held`, which the budget goes by (`texture_budget.rs`), the
//! settings tell and this line falls back on.

/// Who counts.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Source {
    /// Fio: what wgpu's allocator has given its buffers and textures, and
    /// what that took from the driver to put them in (Vulkan, DX12).
    Allocator,
    /// The driver: Metal, all that this program has of the card. `shared`:
    /// the card has no memory of its own, but uses the computer's.
    Metal { shared: bool },
    /// Fio: its textures alone. Nobody tells of the rest (OpenGL).
    #[default]
    Textures,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Memory {
    /// Bytes in use.
    pub used: u64,
    /// Bytes taken from the driver, where that is known to be another number.
    pub taken: Option<u64>,
}

/// Reads it for one card.
pub struct Meter {
    source: Source,
    #[cfg(target_os = "macos")]
    metal: Option<metal::Card>,
}

impl Meter {
    /// For the card `info`, on which something has been made already.
    pub fn new(device: &wgpu::Device, info: &wgpu::AdapterInfo) -> Meter {
        #[cfg(target_os = "macos")]
        if info.backend == wgpu::Backend::Metal {
            let card = metal::Card::named(&info.name);
            return Meter {
                source: card
                    .as_ref()
                    .map_or(Source::Textures, |c| Source::Metal { shared: c.shared() }),
                metal: card,
            };
        }
        let _ = info;
        Meter {
            source: match device.generate_allocator_report() {
                Some(_) => Source::Allocator,
                None => Source::Textures,
            },
            #[cfg(target_os = "macos")]
            metal: None,
        }
    }

    pub fn source(&self) -> Source {
        self.source
    }

    /// How much it is now; `None`: only the textures are known.
    pub fn read(&self, device: &wgpu::Device) -> Option<Memory> {
        #[cfg(target_os = "macos")]
        if let Some(card) = &self.metal {
            return card.used().map(|used| Memory { used, taken: None });
        }
        device.generate_allocator_report().map(|m| Memory {
            used: m.total_allocated_bytes,
            taken: Some(m.total_reserved_bytes),
        })
    }
}

#[cfg(target_os = "macos")]
mod metal {
    use objc2::rc::Retained;
    use objc2::runtime::ProtocolObject;
    use objc2_metal::{MTLCopyAllDevices, MTLDevice};

    /// The system's own object of a card: one for the whole program, so what
    /// it says is of what wgpu made on it too.
    pub struct Card(Retained<ProtocolObject<dyn MTLDevice>>);

    impl Card {
        /// The card of that name, if it is the only one and tells how much is
        /// in use. (Something is, so nothing at all is no answer.)
        pub fn named(name: &str) -> Option<Card> {
            let all = MTLCopyAllDevices();
            let mut its = all.iter().filter(|d| d.name().to_string() == name);
            let card = Card(its.next()?);
            (its.next().is_none() && card.used().is_some()).then_some(card)
        }

        pub fn shared(&self) -> bool {
            self.0.hasUnifiedMemory()
        }

        pub fn used(&self) -> Option<u64> {
            Some(self.0.currentAllocatedSize() as u64).filter(|&n| n > 0)
        }
    }
}
