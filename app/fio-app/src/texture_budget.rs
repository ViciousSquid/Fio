//! How much memory textures may take on this machine, and what gives when
//! that is not enough.
//!
//! [`Budget`] is worked out once at start, from the kind of graphics card and
//! the memory it draws from, or is the number in settings.ini. The map's
//! textures come first (`textures.rs`); Advanced's material maps
//! (`hd_material.rs`) have what is left. Classic makes none of those.
//!
//! [`Places`] says at what size, and in which layer of that size's array,
//! each picture is kept. Within the budget that is its own size. Over it the
//! largest go down a step at a time (2048, 1024, 512, 256): all of the largest
//! size before any of the next, and of one size those asked for last first
//! (what is near was asked for first). It is worked out from the sizes and the
//! order of asking alone, so the order the files are decoded in does not
//! matter, and only when a picture is added or the budget falls.

use crate::quality::Quality;
use crate::textures::{bucket_of, BUCKETS};

pub const MB: u64 = 1 << 20;
const GB: u64 = 1 << 30;

/// What the map's textures may take where memory is no concern, and
/// Advanced's material maps again.
const PLENTY: u64 = 4 * GB;
/// No machine is given less.
pub const LEAST: u64 = 256 * MB;
/// Shared memory from which nothing is held back: 24 GB, less what the
/// firmware and an integrated card keep of it.
const PLENTY_SHARED: u64 = 22 * GB;

/// The bucket a texture goes down to at the lowest, unless the settings say
/// another (256 pixels).
pub const SMALLEST: usize = 2;

/// Whose memory the card draws from.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Card {
    /// Not opened yet.
    Unopened,
    /// The computer's.
    Integrated,
    /// None: the processor draws, from the computer's.
    Software,
    /// Its own.
    Dedicated,
    /// It does not say (a virtual machine's, some OpenGL drivers).
    Unknown,
}

impl Card {
    pub fn of(kind: wgpu::DeviceType) -> Card {
        match kind {
            wgpu::DeviceType::IntegratedGpu => Card::Integrated,
            wgpu::DeviceType::Cpu => Card::Software,
            wgpu::DeviceType::DiscreteGpu => Card::Dedicated,
            wgpu::DeviceType::VirtualGpu | wgpu::DeviceType::Other => Card::Unknown,
        }
    }
}

/// The table: what textures may take in all, and the memory that follows
/// from, in words. `system` is the computer's memory, `own` the card's, where
/// known. (At Low quality it is [`LEAST`].)
pub fn automatic(card: Card, system: Option<u64>, own: Option<u64>) -> (u64, String) {
    let gb = |b: u64| format!("{:.0} GB", (b as f64 / GB as f64).max(1.0));
    let (all, known) = match system {
        Some(s) => (s, format!("{} memory", gb(s))),
        None => (8 * GB, "memory unknown".into()),
    };
    // Shared: the system, the map and the programs beside Fio live there too.
    let shared = match all >= PLENTY_SHARED {
        true => 2 * PLENTY,
        false => all / 6,
    };
    // Its own: a third is left for the frame, the shadows and the desktop. A
    // picture is decoded in the computer's memory, whatever the card has.
    let of_own = |own: u64| (own / 3 * 2).min(all / 2);
    // A card that does not say: a quarter of the computer's, 1 to 6 GB.
    let guess = (all / 4).clamp(GB, 6 * GB);
    let (total, kind) = match (card, own) {
        (Card::Integrated, _) => (shared, "integrated graphics".into()),
        (Card::Software, _) => (shared, "software graphics".into()),
        (Card::Dedicated, Some(v)) => (of_own(v), format!("graphics card with {}", gb(v))),
        (Card::Dedicated, None) => (
            of_own(guess),
            format!("graphics card taken for {}", gb(guess)),
        ),
        (Card::Unknown, _) => (shared.min(of_own(guess)), "unknown graphics".into()),
        // Whatever it is, it will be given no more than this.
        (Card::Unopened, _) => (all / 2, "graphics not started".into()),
    };
    // (In whole MB, up: a third of 8 GB is no round number.)
    let total = total.clamp(LEAST, 2 * PLENTY).div_ceil(MB) * MB;
    (total, format!("{kind}, {known}"))
}

/// What textures may take together.
#[derive(Clone, Debug, PartialEq)]
pub struct Budget {
    /// In bytes: the map's textures and Advanced's material maps.
    pub total: u64,
    /// What it is unless settings.ini says otherwise: at Low, and at any
    /// higher level of quality.
    pub auto: [u64; 2],
    /// The level that suits this machine (`machine.rs`).
    pub suits: Quality,
    /// The bucket a texture goes down to at the lowest.
    pub smallest: usize,
    /// What the machine has, in words.
    pub found: String,
    /// settings.ini says how much.
    pub by_hand: bool,
    /// The driver refused some of it, and `total` is less than was planned.
    pub lowered: bool,
}

impl Default for Budget {
    /// Nothing held back.
    fn default() -> Budget {
        Budget::of(2 * PLENTY)
    }
}

impl Budget {
    pub fn of(total: u64) -> Budget {
        Budget {
            total,
            auto: [total; 2],
            suits: Quality::High,
            smallest: SMALLEST,
            found: String::new(),
            by_hand: false,
            lowered: false,
        }
    }

    /// Before the card is opened (the map's textures are asked for then): no
    /// less than [`Budget::new`] will say.
    pub fn before_the_card(ini: &str) -> Budget {
        Budget::from_settings(ini, Card::Unopened, Quality::High, system_memory(), None)
    }

    /// This machine's.
    pub fn new(ini: &str, card: &wgpu::AdapterInfo) -> Budget {
        let kind = Card::of(card.device_type);
        let own = (kind == Card::Dedicated)
            .then(|| card_memory(card))
            .flatten();
        Budget::from_settings(ini, kind, Quality::automatic(), system_memory(), own)
    }

    /// `[Renderer] texture_memory` (`auto`, or MB) and `texture_smallest`
    /// (pixels), for a machine with this card and memory.
    pub fn from_settings(
        ini: &str,
        card: Card,
        suits: Quality,
        system: Option<u64>,
        own: Option<u64>,
    ) -> Budget {
        let (total, found) = automatic(card, system, own);
        let low = LEAST.min(total);
        Budget {
            found,
            auto: [low, total],
            suits,
            ..Budget::of(total)
        }
        .chosen(ini)
    }

    /// What Automatic comes to at `level`.
    pub fn auto_at(&self, level: Quality) -> u64 {
        self.auto[usize::from(level != Quality::Low)]
    }

    /// The same machine with what settings.ini says now.
    pub fn chosen(&self, ini: &str) -> Budget {
        let get = |key: &str| crate::settings::get_ini(ini, "Renderer", key);
        let by_hand = get("texture_memory").as_deref().and_then(by_hand);
        let level = crate::quality::asked(ini).unwrap_or(self.suits);
        let row = crate::graphics::row(crate::graphics::Knob::SmallestTexture);
        let side = get("texture_smallest")
            .and_then(|v| v.trim().parse::<u32>().ok())
            .unwrap_or(row.auto[level as usize] as u32);
        let smallest = bucket_of(side, side).min(4);
        let total = by_hand.unwrap_or(self.auto_at(level));
        Budget {
            // (What the driver refused it will refuse again.)
            total: if self.lowered {
                total.min(self.total)
            } else {
                total
            },
            auto: self.auto,
            suits: self.suits,
            smallest,
            found: self.found.clone(),
            by_hand: by_hand.is_some(),
            lowered: self.lowered,
        }
    }

    /// What one of the two may take where the other leaves it room.
    fn half(&self) -> u64 {
        self.total.min(PLENTY.max(self.total / 2))
    }

    /// What the map's textures may take: with material maps beside them, a
    /// quarter is left for those.
    pub fn for_the_map(&self, with_maps: bool) -> u64 {
        if with_maps {
            self.half().min(self.total / 4 * 3)
        } else {
            self.half()
        }
    }

    /// What Advanced's material maps may take, where the map's textures would
    /// take `wanted` at their own sizes, and their arrays some to spare.
    pub fn for_the_maps(&self, wanted: u64) -> u64 {
        let most = self.for_the_map(true);
        let taken = most.min(wanted + spare(most) * BUCKETS.len() as u64);
        (self.total - taken).min(self.half())
    }

    /// The line in the log.
    pub fn line(&self) -> String {
        format!(
            "Textures may take {} ({}): {}",
            size(self.total),
            if self.by_hand {
                "set by hand"
            } else {
                "automatic"
            },
            self.found
        )
    }
}

/// `texture_memory` as a number of MB, in bytes; None: automatic.
pub fn by_hand(value: &str) -> Option<u64> {
    let mb = value.trim().parse::<u64>().ok().filter(|&mb| mb > 0)?;
    Some(mb.clamp(64, 1 << 20) * MB)
}

/// A size in words.
pub fn size(bytes: u64) -> String {
    if bytes < GB {
        return format!("{} MB", bytes.div_ceil(MB));
    }
    let n = format!("{:.1}", bytes as f64 / GB as f64);
    format!("{} GB", n.trim_end_matches(".0"))
}

/// What a layer of `bucket` takes, with its mips.
pub fn layer_bytes(bucket: usize) -> u64 {
    u64::from(BUCKETS[bucket]).pow(2) * 16 / 3
}

/// The most an array may have to spare, of `most` bytes for all.
fn spare(most: u64) -> u64 {
    most / 128
}

/// Drop the largest levels of a mip chain until it is `bucket`'s.
pub fn trim(mips: &mut Vec<Vec<u8>>, bucket: usize) {
    let levels = crate::textures::mips_of(BUCKETS[bucket]) as usize;
    if mips.len() > levels {
        mips.drain(..mips.len() - levels);
    }
}

/// Where a picture is kept: a layer of its bucket's array.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Place {
    pub bucket: usize,
    pub index: u32,
}

/// Where each picture of one kind is kept (the module's comment).
pub struct Places {
    /// Each one's own bucket, in the order asked for.
    own: Vec<u8>,
    at: Vec<Place>,
    /// Layers per bucket: as kept, and at their own sizes.
    counts: [u32; BUCKETS.len()],
    own_counts: [u32; BUCKETS.len()],
    most: u64,
    smallest: usize,
    /// Array layers a picture has (a material has two).
    per: u32,
    /// Pictures an array may hold.
    longest: u32,
    /// How many are kept smaller than they are.
    smaller: usize,
    /// Bumped when one that had a place gets another.
    pub moved: u64,
}

impl Places {
    pub fn new(per: u32, longest: u32) -> Places {
        Places {
            own: Vec::new(),
            at: Vec::new(),
            counts: Default::default(),
            own_counts: Default::default(),
            most: u64::MAX,
            smallest: SMALLEST,
            per,
            longest,
            smaller: 0,
            moved: 0,
        }
    }

    pub fn len(&self) -> usize {
        self.at.len()
    }

    pub fn is_empty(&self) -> bool {
        self.at.is_empty()
    }

    pub fn at(&self, i: usize) -> Place {
        self.at[i]
    }

    pub fn all(&self) -> &[Place] {
        &self.at
    }

    pub fn count(&self, bucket: usize) -> u32 {
        self.counts[bucket]
    }

    pub fn per(&self) -> u32 {
        self.per
    }

    pub fn most(&self) -> u64 {
        self.most
    }

    pub fn smaller(&self) -> usize {
        self.smaller
    }

    fn bytes(&self, counts: &[u32; BUCKETS.len()]) -> u64 {
        let of = |(b, &n): (usize, &u32)| u64::from(n * self.per) * layer_bytes(b);
        counts.iter().enumerate().map(of).sum()
    }

    /// What they take, and what they would take at their own sizes.
    pub fn held(&self) -> u64 {
        self.bytes(&self.counts)
    }

    pub fn wanted(&self) -> u64 {
        self.bytes(&self.own_counts)
    }

    /// Whether `bucket` has as many pictures of that size as an array holds.
    pub fn full(&self, bucket: usize) -> bool {
        self.own_counts[bucket] >= self.longest
    }

    /// Another picture of `bucket`'s size. [`Places::settle`] is to follow.
    pub fn add(&mut self, bucket: usize) -> usize {
        self.own.push(bucket as u8);
        self.own_counts[bucket] += 1;
        let index = self.counts[bucket];
        self.at.push(Place { bucket, index });
        self.counts[bucket] += 1;
        self.at.len() - 1
    }

    /// They may take `most`, and go down to `smallest` for it. What has been
    /// made smaller has lost its detail: from then on both only fall.
    /// [`Places::settle`] is to follow.
    pub fn allow(&mut self, most: u64, smallest: usize) {
        if self.smaller == 0 {
            (self.most, self.smallest) = (most, smallest);
        } else {
            self.most = self.most.min(most);
            self.smallest = self.smallest.min(smallest);
        }
    }

    /// An array holds `longest` pictures. Whether that is news;
    /// [`Places::settle`] is to follow.
    pub fn hold_to(&mut self, longest: u32) -> bool {
        let news = self.longest != longest;
        self.longest = longest;
        news
    }

    /// Fit them in what they may take. Whether any is kept elsewhere now;
    /// a few compares when all fit.
    pub fn settle(&mut self) -> bool {
        let long = |counts: &[u32; BUCKETS.len()]| counts.iter().any(|&n| n > self.longest);
        if self.held() <= self.most && !long(&self.counts) {
            return false;
        }
        // From their own sizes, so that it is the same however they came.
        let mut now = self.own.clone();
        let mut held = self.wanted();
        for b in (self.smallest + 1..BUCKETS.len()).rev() {
            let less = u64::from(self.per) * (layer_bytes(b) - layer_bytes(b - 1));
            for n in now.iter_mut().rev().filter(|n| **n == b as u8) {
                if held <= self.most {
                    break;
                }
                *n -= 1;
                held -= less;
            }
        }
        // (Detail that is gone does not come back.)
        for (n, at) in now.iter_mut().zip(&self.at) {
            *n = (*n).min(at.bucket as u8);
        }
        // An array holds so many: the last of the rest a step further down.
        let mut counts = [0; BUCKETS.len()];
        now.iter().for_each(|&n| counts[n as usize] += 1);
        for b in (1..BUCKETS.len()).rev() {
            for n in now.iter_mut().rev().filter(|n| **n == b as u8) {
                if counts[b] <= self.longest {
                    break;
                }
                *n -= 1;
                counts[b] -= 1;
                counts[b - 1] += 1;
            }
        }
        self.counts = Default::default();
        let mut moved = false;
        for (at, &n) in self.at.iter_mut().zip(&now) {
            let bucket = n as usize;
            let index = self.counts[bucket];
            self.counts[bucket] += 1;
            let to = Place { bucket, index };
            moved |= *at != to;
            *at = to;
        }
        self.smaller = now.iter().zip(&self.own).filter(|(n, own)| n < own).count();
        self.moved += u64::from(moved);
        moved
    }

    /// The driver refused the room for them: less, or None when they are as
    /// small as they can be. [`Places::settle`] is to follow.
    pub fn refused(&mut self) -> Option<u64> {
        let least = self.bytes(&{
            let mut all = [0; BUCKETS.len()];
            all[0] = self.at.len() as u32;
            all
        });
        let held = self.held();
        if held <= least {
            return None;
        }
        self.most = (held / 4 * 3).max(least);
        self.smallest = 0;
        Some(self.most)
    }

    /// Room to make in `bucket`'s array, in pictures: for those there are,
    /// and some to spare so that it is not made anew for each that is added.
    /// That is up to double, but no more than [`spare`], and all arrays
    /// together no more than they may take.
    pub fn room(&self, bucket: usize, longest: u32) -> u32 {
        let n = self.counts[bucket];
        if n == 0 {
            return 0;
        }
        let ample = if n <= 128 {
            n.next_power_of_two().max(4)
        } else {
            n.next_multiple_of(64)
        };
        let left = self.most.saturating_sub(self.held());
        let spare = spare(self.most).min(left / BUCKETS.len() as u64);
        let spare = spare / (u64::from(self.per) * layer_bytes(bucket));
        ample
            .min(n.saturating_add(u32::try_from(spare).unwrap_or(u32::MAX)))
            .min(longest)
    }
}

/// The computer's memory in bytes, as the system says; None: it does not.
pub fn system_memory() -> Option<u64> {
    #[cfg(any(target_os = "linux", target_os = "android"))]
    {
        meminfo(&std::fs::read_to_string("/proc/meminfo").ok()?)
    }
    #[cfg(windows)]
    {
        use windows_sys::Win32::System::SystemInformation::{GlobalMemoryStatusEx, MEMORYSTATUSEX};
        let mut m = MEMORYSTATUSEX {
            dwLength: std::mem::size_of::<MEMORYSTATUSEX>() as u32,
            ..Default::default()
        };
        // SAFETY: `m` is the structure the call fills, its size in it.
        (unsafe { GlobalMemoryStatusEx(&mut m) } != 0).then_some(m.ullTotalPhys)
    }
    #[cfg(target_os = "macos")]
    {
        let mut bytes = 0u64;
        let mut len = std::mem::size_of::<u64>();
        // SAFETY: the name ends in a zero, and `bytes` holds `len` bytes.
        let err = unsafe {
            libc::sysctlbyname(
                c"hw.memsize".as_ptr(),
                (&raw mut bytes).cast(),
                &mut len,
                std::ptr::null_mut(),
                0,
            )
        };
        (err == 0 && bytes > 0).then_some(bytes)
    }
    #[cfg(not(any(
        target_os = "linux",
        target_os = "android",
        windows,
        target_os = "macos"
    )))]
    None
}

/// `MemTotal` of /proc/meminfo.
#[cfg_attr(not(any(target_os = "linux", target_os = "android")), allow(dead_code))]
fn meminfo(text: &str) -> Option<u64> {
    let line = text.lines().find_map(|l| l.strip_prefix("MemTotal:"))?;
    let kb: u64 = line.trim().strip_suffix("kB")?.trim().parse().ok()?;
    Some(kb * 1024)
}

/// The memory of a card that has its own, where the system says without the
/// driver being asked: Linux for AMD's, Windows for all. (wgpu does not.)
fn card_memory(card: &wgpu::AdapterInfo) -> Option<u64> {
    #[cfg(target_os = "linux")]
    {
        let bus = &card.device_pci_bus_id;
        let plain = |c: char| c.is_ascii_hexdigit() || c == ':' || c == '.';
        if bus.is_empty() || bus.contains("..") || !bus.chars().all(plain) {
            return None;
        }
        let file = format!("/sys/bus/pci/devices/{bus}/mem_info_vram_total");
        let bytes = std::fs::read_to_string(file).ok()?.trim().parse().ok()?;
        Some(bytes).filter(|&b| b > 0)
    }
    #[cfg(windows)]
    {
        windows_card_memory(card.vendor, card.device)
    }
    #[cfg(not(any(target_os = "linux", windows)))]
    {
        let _ = card;
        None
    }
}

/// What the display driver wrote in the registry when it was installed, for
/// the card of these PCI ids.
#[cfg(windows)]
fn windows_card_memory(vendor: u32, device: u32) -> Option<u64> {
    use windows_sys::Win32::System::Registry::{RegGetValueW, HKEY_LOCAL_MACHINE, RRF_RT_ANY};
    let read = |key: &str, value: &str, buf: &mut [u8]| -> Option<usize> {
        let wide = |s: &str| s.encode_utf16().chain([0]).collect::<Vec<u16>>();
        let (key, value) = (wide(key), wide(value));
        let mut len = buf.len() as u32;
        // SAFETY: the names end in a zero and `buf` holds `len` bytes.
        let err = unsafe {
            RegGetValueW(
                HKEY_LOCAL_MACHINE,
                key.as_ptr(),
                value.as_ptr(),
                RRF_RT_ANY,
                std::ptr::null_mut(),
                buf.as_mut_ptr().cast(),
                &mut len,
            )
        };
        (err == 0).then_some(len as usize)
    };
    let class = "SYSTEM\\CurrentControlSet\\Control\\Class\\{4d36e968-e325-11ce-bfc1-08002be10318}";
    let wanted = format!("ven_{vendor:04x}&dev_{device:04x}");
    (0..32).find_map(|i| {
        let key = format!("{class}\\{i:04}");
        let mut id = [0u8; 512];
        let n = read(&key, "MatchingDeviceId", &mut id)?;
        let id: Vec<u16> = id[..n]
            .chunks_exact(2)
            .map(|c| u16::from_le_bytes([c[0], c[1]]))
            .collect();
        if !String::from_utf16_lossy(&id)
            .to_lowercase()
            .contains(&wanted)
        {
            return None;
        }
        let mut bytes = [0u8; 8];
        let n = read(&key, "HardwareInformation.qwMemorySize", &mut bytes)?;
        Some(u64::from_le_bytes(bytes)).filter(|&b| n == 8 && b > 0)
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn total(card: Card, system: f64, own: Option<f64>) -> u64 {
        let b = |gb: f64| (gb * GB as f64) as u64;
        automatic(card, Some(b(system)), own.map(b)).0 / MB
    }

    #[test]
    fn the_table() {
        // (GB of memory, MB for textures)
        for (gb, mb) in [
            (1.0, 256),
            (2.0, 342),
            (4.0, 683),
            (8.0, 1366),
            (16.0, 2731),
            (18.0, 3072),
            (24.0, 8192),
            (64.0, 8192),
        ] {
            assert_eq!(total(Card::Integrated, gb, None), mb, "{gb} GB shared");
            assert_eq!(total(Card::Software, gb, None), mb);
        }
        // What the system says is less than what is sold as 4, 8, 16, 24 GB.
        assert_eq!(total(Card::Integrated, 3.7, None), 632);
        assert_eq!(total(Card::Integrated, 7.6, None), 1298);
        assert_eq!(total(Card::Integrated, 15.3, None), 2612);
        assert_eq!(total(Card::Integrated, 23.1, None), 8192);
        // (GB of the card's own, MB for textures), with 32 GB beside it.
        for (gb, mb) in [
            (1.0, 683),
            (2.0, 1366),
            (4.0, 2731),
            (6.0, 4096),
            (8.0, 5462),
            (12.0, 8192),
            (24.0, 8192),
        ] {
            assert_eq!(
                total(Card::Dedicated, 32.0, Some(gb)),
                mb,
                "{gb} GB of its own"
            );
        }
        // It does not say: by the computer it is in.
        for (gb, mb) in [
            (4.0, 683),
            (8.0, 1366),
            (16.0, 2731),
            (32.0, 4096),
            (64.0, 4096),
        ] {
            assert_eq!(total(Card::Dedicated, gb, None), mb, "in {gb} GB");
        }
        // A large card in a small computer.
        assert_eq!(total(Card::Dedicated, 4.0, Some(8.0)), 2048);
        assert_eq!(total(Card::Unknown, 32.0, None), 4096);
        assert_eq!(total(Card::Unknown, 8.0, None), 1366);
        assert_eq!(automatic(Card::Integrated, None, None).0 / MB, 1366);
        // At Low, the least on any computer; elsewhere all it can give.
        let at = |gb, level| {
            let (own, system) = (Some(gb * GB), Some(32 * GB));
            let b = Budget::from_settings("", Card::Dedicated, level, system, own);
            (b.total / MB, b.smallest)
        };
        for gb in [1, 8, 24] {
            assert_eq!(at(gb, Quality::Low), (256, 0), "{gb} GB");
        }
        assert_eq!(at(8, Quality::Medium), at(8, Quality::Ultra));
        assert_eq!(at(8, Quality::High), (5462, SMALLEST));
        let said = |card, system: u64, own| automatic(card, Some(system * GB), own).1;
        assert_eq!(
            said(Card::Software, 8, None),
            "software graphics, 8 GB memory"
        );
        assert_eq!(
            said(Card::Dedicated, 32, Some(8 * GB)),
            "graphics card with 8 GB, 32 GB memory"
        );
        assert_eq!(
            said(Card::Dedicated, 16, None),
            "graphics card taken for 4 GB, 16 GB memory",
            "an estimate says so"
        );
    }

    #[test]
    fn what_is_asked_before_the_card_is_known_is_never_too_small() {
        for system in [1.0, 2.0, 3.7, 4.0, 8.0, 15.5, 16.0, 24.0, 32.0, 128.0] {
            let first = total(Card::Unopened, system, None);
            for card in [
                Card::Integrated,
                Card::Software,
                Card::Dedicated,
                Card::Unknown,
            ] {
                for own in [None, Some(1.0), Some(8.0), Some(48.0)] {
                    assert!(
                        total(card, system, own) <= first,
                        "{card:?} {own:?} in {system}"
                    );
                }
            }
        }
    }

    #[test]
    fn the_two_shares() {
        let b = |mb: u64| Budget::of(mb * MB);
        // Plenty: 4 GB each, as it was.
        assert_eq!(b(8192).for_the_map(false), PLENTY);
        assert_eq!(b(8192).for_the_map(true), PLENTY);
        for wanted in [0, GB, 9 * GB] {
            assert_eq!(b(8192).for_the_maps(wanted), PLENTY);
        }
        assert_eq!(b(5462).for_the_map(true), PLENTY, "a card of 8 GB");
        // Little: the map has all of it, or leaves a quarter.
        assert_eq!(b(512).for_the_map(false), 512 * MB);
        assert_eq!(b(512).for_the_map(true), 384 * MB);
        assert_eq!(b(512).for_the_maps(100 * MB), 394 * MB);
        assert_eq!(b(512).for_the_maps(2 * GB), 128 * MB);
        for t in [64, 512, 1366, 4096, 5462, 8192, 20_000] {
            for w in [0, 300, 4000, 90_000] {
                let map = b(t).for_the_map(true).min(w * MB);
                assert!(map + b(t).for_the_maps(w * MB) <= t * MB);
            }
        }
    }

    #[test]
    fn settings_have_the_last_word() {
        let of = |ini: &str| {
            Budget::from_settings(ini, Card::Integrated, Quality::High, Some(16 * GB), None)
        };
        let auto = of("");
        assert_eq!(
            (auto.total / MB, auto.smallest, auto.by_hand),
            (2731, 2, false)
        );
        assert_eq!(auto.found, "integrated graphics, 16 GB memory");
        assert_eq!(
            auto.line(),
            "Textures may take 2.7 GB (automatic): integrated graphics, 16 GB memory"
        );
        for same in ["auto", "Auto", "", "lots", "0", "-5"] {
            assert_eq!(of(&format!("[Renderer]\ntexture_memory = {same}\n")), auto);
        }
        let b = of("[Renderer]\ntexture_memory = 700\ntexture_smallest = 128\n");
        assert_eq!((b.total, b.smallest, b.by_hand), (700 * MB, 1, true));
        assert_eq!(of("[Renderer]\ntexture_memory = 1\n").total, 64 * MB);
        // Chosen again without looking at the machine again.
        assert_eq!(b.chosen(""), auto);
        let refused = Budget {
            total: 300 * MB,
            lowered: true,
            ..auto.clone()
        };
        assert_eq!(refused.chosen("").total, 300 * MB);
        assert_eq!(size(700 * MB), "700 MB");
        assert_eq!(size(4 * GB), "4 GB");
    }

    #[test]
    fn memory_is_read() {
        assert_eq!(
            meminfo("MemTotal:       16384 kB\nMemFree: 1 kB\n"),
            Some(16 * MB)
        );
        assert_eq!(meminfo("MemFree: 1 kB\n"), None);
        if cfg!(any(target_os = "linux", windows, target_os = "macos")) {
            assert!(system_memory().unwrap() > 256 * MB);
        }
    }

    fn places(most: u64, own: &[usize]) -> Places {
        let mut p = Places::new(1, 2048);
        p.allow(most, SMALLEST);
        own.iter().for_each(|&b| _ = p.add(b));
        p.settle();
        p
    }

    fn sides(p: &Places) -> Vec<u32> {
        p.all().iter().map(|a| BUCKETS[a.bucket]).collect()
    }

    #[test]
    fn the_largest_go_first_a_step_at_a_time() {
        let own = [5, 0, 5, 4, 3, 5, 2];
        let whole: u64 = own.iter().map(|&b| layer_bytes(b)).sum();
        let p = places(whole, &own);
        assert_eq!((p.held(), p.smaller(), p.moved), (whole, 0, 0));
        assert_eq!(sides(&p), [2048, 64, 2048, 1024, 512, 2048, 256]);
        // One byte short: the last asked for of the largest, one step.
        let p = places(whole - 1, &own);
        assert_eq!(sides(&p), [2048, 64, 2048, 1024, 512, 1024, 256]);
        assert_eq!(p.smaller(), 1);
        // All of the largest before any of the next.
        let p = places(whole - 3 * (layer_bytes(5) - layer_bytes(4)) - 1, &own);
        assert_eq!(sides(&p), [1024, 64, 1024, 1024, 512, 512, 256]);
        // Never below the smallest, whatever is asked; small ones are left.
        let p = places(0, &own);
        assert_eq!(sides(&p), [256, 64, 256, 256, 256, 256, 256]);
        assert_eq!(p.wanted(), whole);
        // Each has a layer to itself.
        for b in 0..BUCKETS.len() {
            let mut at: Vec<u32> = (p.all().iter().filter(|a| a.bucket == b))
                .map(|a| a.index)
                .collect();
            at.sort_unstable();
            assert_eq!(at, (0..p.count(b)).collect::<Vec<_>>());
        }
    }

    /// Asked for at once or one by one, under the budget from the start or
    /// only once the card is known: the same.
    #[test]
    fn it_is_the_same_however_they_came() {
        let mut seed = 7u32;
        let mut next = |n: u32| {
            seed = seed.wrapping_mul(1664525).wrapping_add(1013904223);
            (seed >> 16) % n
        };
        for _ in 0..200 {
            let own: Vec<usize> = (0..1 + next(60)).map(|_| next(6) as usize).collect();
            let whole: u64 = own.iter().map(|&b| layer_bytes(b)).sum();
            let most = whole / 100 * u64::from(next(120));
            let at_once = places(most, &own);
            let mut singly = places(most, &[]);
            let mut was: Vec<Place> = Vec::new();
            for &b in &own {
                singly.add(b);
                singly.settle();
                for (was, now) in was.iter().zip(singly.all()) {
                    assert!(now.bucket <= was.bucket, "detail does not come back");
                }
                was = singly.all().to_vec();
            }
            let mut later = places(whole, &own);
            later.allow(most.max(whole / 2), SMALLEST);
            later.settle();
            later.allow(most, SMALLEST);
            later.settle();
            assert_eq!(at_once.all(), singly.all());
            assert_eq!(at_once.all(), later.all());
            let least = own.iter().all(|&b| b <= SMALLEST)
                || at_once.all().iter().all(|a| a.bucket <= SMALLEST);
            assert!(at_once.held() <= most || least);
        }
    }

    #[test]
    fn what_has_lost_its_detail_does_not_get_it_back() {
        let mut p = places(layer_bytes(4), &[5]);
        p.allow(PLENTY, 5);
        assert!(!p.settle());
        assert_eq!(sides(&p), [1024]);
        // None has: a larger budget is as good as a new one.
        let mut p = places(layer_bytes(5), &[5]);
        p.allow(PLENTY, SMALLEST);
        assert_eq!(p.most(), PLENTY);
    }

    #[test]
    fn an_array_that_is_full_does_not_lose_any() {
        let mut p = Places::new(2, 4);
        p.allow(0, SMALLEST);
        (0..14).for_each(|_| _ = p.add(3));
        assert!(p.settle());
        assert_eq!(sides(&p)[..4], [256; 4]);
        assert_eq!(sides(&p)[4..8], [128; 4]);
        assert_eq!(sides(&p)[8..], [64; 6], "past it only at the very end");
        assert!(p.full(3) && !p.full(2));
    }

    #[test]
    fn a_refusal_lowers_it_until_nothing_is_left_to_give() {
        let mut p = places(PLENTY, &[5; 40]);
        let mut held = p.held();
        while p.refused().is_some() {
            assert!(p.settle());
            assert!(p.held() <= held / 4 * 3 || p.held() == 40 * layer_bytes(0));
            held = p.held();
        }
        assert_eq!(sides(&p), [64; 40]);
    }

    #[test]
    fn little_is_made_to_spare() {
        let room = |most: u64, n: usize, b: usize| places(most, &vec![b; n]).room(b, 2048);
        assert_eq!(room(PLENTY, 5, 0), 8);
        assert_eq!(room(PLENTY, 1, 3), 4);
        assert_eq!(room(PLENTY, 65, 5), 65 + 1, "not 128, 1.3 GB more");
        assert_eq!(room(PLENTY, 129, 2), 192);
        assert_eq!(room(512 * MB, 65, 3), 65 + 3);
        assert_eq!(room(512 * MB, 65, 4), 65);
        assert_eq!(room(512 * MB, 20, 5), 20);
        assert_eq!(room(PLENTY, 0, 5), 0);
        assert_eq!(places(PLENTY, &[0; 5]).room(0, 5), 5);
        // In all, no more than a twentieth over what is used, nor than they
        // may take.
        for most in [512 * MB, GB, 2 * GB, PLENTY] {
            let own: Vec<usize> = (0..400).map(|i| i % 6).collect();
            let p = places(most, &own);
            let made: u64 = (0..6)
                .map(|b| u64::from(p.room(b, 2048)) * layer_bytes(b))
                .sum();
            assert!(made <= p.held() + most / 20);
            assert!(made <= most);
        }
    }

    #[test]
    fn a_chain_is_cut_to_its_bucket() {
        let mut m = crate::textures::mip_chain(vec![9; 512 * 512 * 4], 512);
        trim(&mut m, 2);
        assert_eq!((m.len(), m[0].len()), (9, 256 * 256 * 4));
        trim(&mut m, 4);
        assert_eq!(m.len(), 9, "it does not grow");
    }
}
