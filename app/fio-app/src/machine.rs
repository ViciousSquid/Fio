//! The machine Fio runs on, and whether it is a low-power one: asked in one
//! place, once, and kept.
//!
//! What decides is a **model**, the processor's or the graphics', never a
//! maker's name alone: a Surface Pro 9's SQ3 and a Snapdragon X Elite both have
//! an Adreno, and only the first is low power. The models are in [`PROCESSORS`]
//! and [`GRAPHICS`]; to teach Fio another, add a row. One in neither goes by the
//! kind of card and the memory, and the reason says that it was not known.
//!
//! The graphics are known only once they are open ([`opened`]). What must be
//! decided sooner goes by the processor and waits for nothing.

use crate::quality::Quality;
use crate::texture_budget::{system_memory, Card};
use std::sync::OnceLock;

/// A model: words of its name, as [`words`] leaves them (`*`: and whatever
/// follows in the last one), and whether it is low power.
type Row = (&'static str, bool);

/// ARM processors, whose graphics come with them. (Every x86 one may have any.)
const PROCESSORS: &[Row] = &[
    ("apple", false),
    // Snapdragon X, X Plus, X Elite and X2 (Oryon cores).
    ("snapdragon x", false),
    ("snapdragon x2*", false),
    ("x elite", false),
    ("x plus", false),
    ("x1e*", false),
    ("x1p*", false),
    ("x2e*", false),
    ("x2p*", false),
    ("oryon", false),
    // The same on Linux, which gives numbers: Qualcomm, Oryon.
    ("0x51 0x001", false),
    // Servers and workstations.
    ("ampere*", false),
    ("graviton*", false),
    ("neoverse*", false),
    // Surface Pro X and Pro 9, and the Snapdragons they are made from.
    ("sq1", true),
    ("sq2", true),
    ("sq3", true),
    ("7c", true),
    ("8c", true),
    ("8cx", true),
];

/// Graphics. A separate card needs no row.
const GRAPHICS: &[Row] = &[
    ("apple m*", false),
    ("adreno x1", false),
    ("adreno x2", false),
    ("adreno 6*", true),
    ("intel hd graphics", true),
    ("intel uhd graphics", true),
    ("intel arc", false),
    ("radeon 610m", true),
    ("radeon 680m", false),
    ("radeon 760m", false),
    ("radeon 780m", false),
    ("radeon 860m", false),
    ("radeon 880m", false),
    ("radeon 890m", false),
    ("radeon 8040s", false),
    ("radeon 8050s", false),
    ("radeon 8060s", false),
    // Cards of their own, where the driver does not say so (OpenGL).
    ("geforce", false),
    ("radeon rx", false),
];

/// Below this, built-in graphics that are in no row are taken for low power:
/// 12 GB.
const LITTLE: u64 = 12 << 30;

/// Low power or not, how much of the picture suits it, and why.
#[derive(Clone, Debug, PartialEq)]
pub struct Answer {
    pub low_power: bool,
    /// What Automatic comes to (`quality.rs`).
    pub suits: Quality,
    pub reason: String,
}

fn answer(low_power: bool, reason: impl Into<String>) -> Answer {
    Answer {
        low_power,
        suits: if low_power {
            Quality::Low
        } else {
            Quality::High
        },
        reason: reason.into(),
    }
}

/// A name as words between single blanks, lower case, without its trademarks.
fn words(name: &str) -> String {
    let mut n = name.to_lowercase();
    for mark in ["(r)", "(tm)", "(c)", "\u{ae}", "\u{2122}"] {
        n = n.replace(mark, " ");
    }
    let parts = n.split(|c: char| !c.is_alphanumeric());
    let parts: Vec<&str> = parts.filter(|p| !p.is_empty()).collect();
    format!(" {} ", parts.join(" "))
}

/// Whether `name` is one of `rows`' models, and what that row says.
fn low(rows: &[Row], name: &str) -> Option<bool> {
    let name = words(name);
    let is = |model: &str| match model.strip_suffix('*') {
        Some(start) => name.contains(&format!(" {start}")),
        None => name.contains(&format!(" {model} ")),
    };
    rows.iter().find(|r| is(r.0)).map(|r| r.1)
}

/// A name to show: no trademarks, clock speed, or what comes after a dash or in
/// brackets.
fn plain(name: &str) -> String {
    let mut n = name.to_string();
    for mark in ["(R)", "(TM)", "(tm)", "(r)", "\u{ae}", "\u{2122}"] {
        n = n.replace(mark, " ");
    }
    let end = [" - ", " (", " @"].iter().filter_map(|m| n.find(m)).min();
    n.truncate(end.unwrap_or(n.len()));
    n.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// The rule, from what it goes by: `FIO_ARM_MODE`, whether the processor is an
/// ARM and its name, the graphics Fio draws with (once they are open) and the
/// computer's memory.
pub fn judge(
    forced: &str,
    arm: bool,
    processor: &str,
    graphics: Option<(&str, Card)>,
    memory: Option<u64>,
) -> Answer {
    match forced.trim().to_ascii_lowercase().as_str() {
        "1" | "true" | "yes" | "on" => return answer(true, "forced by FIO_ARM_MODE"),
        "0" | "false" | "no" | "off" => return answer(false, "disabled by FIO_ARM_MODE"),
        _ => {}
    }
    let of = |name: &str, low: bool, what: &str| {
        let how = if low { "low-power" } else { "high-performance" };
        answer(low, format!("{}, {how} {what}", plain(name)))
    };
    // (The processor draws: that says nothing of the machine, but it is slow.)
    if graphics.is_some_and(|g| g.1 == Card::Software) {
        let machine = judge("", arm, processor, None, memory);
        return Answer {
            suits: Quality::Low,
            reason: format!("no graphics card, the processor draws; {}", machine.reason),
            ..machine
        };
    }
    if arm {
        if let Some(l) = low(PROCESSORS, processor) {
            return of(processor, l, "processor");
        }
    }
    let graphics = graphics.filter(|g| !g.0.trim().is_empty());
    if let Some((name, kind)) = graphics {
        if kind == Card::Dedicated {
            return answer(false, format!("{}, a separate graphics card", plain(name)));
        }
        // (An ARM's graphics may be named for the processor.)
        let known = low(GRAPHICS, name).or_else(|| low(PROCESSORS, name).filter(|_| arm));
        if let Some(l) = known {
            return of(name, l, "graphics");
        }
        if !arm {
            let little = memory.is_some_and(|m| m < LITTLE);
            let how = if little { "under" } else { "at least" };
            let known = answer(
                little,
                format!("{} not known; built in, {how} 12 GB memory", plain(name)),
            );
            // (Built in and in no row: the whole picture is a lot to ask.)
            return Answer {
                suits: known.suits.min(Quality::Medium),
                ..known
            };
        }
    }
    if arm {
        return answer(true, "ARM processor not known, taken for low power");
    }
    answer(false, "x64/x86 processor detected")
}

const ARM: bool = cfg!(any(target_arch = "aarch64", target_arch = "arm"));

fn judge_this(graphics: Option<(&str, Card)>, processor: &str) -> Answer {
    let forced = std::env::var("FIO_ARM_MODE").unwrap_or_default();
    judge(&forced, ARM, processor, graphics, system_memory())
}

/// By the processor alone, and once the graphics are open by those too.
static AT_FIRST: OnceLock<Answer> = OnceLock::new();
static KNOWN: OnceLock<Answer> = OnceLock::new();

/// Whether this is a low-power machine, and why, as well as is known by now.
pub fn low_power() -> &'static Answer {
    KNOWN.get().unwrap_or_else(|| {
        AT_FIRST.get_or_init(|| {
            // (An x86's name decides nothing: not asked for.)
            let name = if ARM {
                crate::settings::cpu_name()
            } else {
                String::new()
            };
            judge_this(None, &name)
        })
    })
}

/// The graphics are open: `card` is what Fio draws with. Returns the line for
/// the log.
pub fn opened(card: &wgpu::AdapterInfo) -> String {
    let processor = crate::settings::cpu_name();
    let kind = Card::of(card.device_type);
    let a = KNOWN.get_or_init(|| judge_this(Some((&card.name, kind)), &processor));
    line(a, &processor, &card.name)
}

fn line(a: &Answer, processor: &str, graphics: &str) -> String {
    let cores = std::thread::available_parallelism().map_or(1, |n| n.get());
    let name = match plain(processor) {
        n if n.is_empty() => "processor not known".to_string(),
        n => n,
    };
    format!(
        "{name}, {cores} cores, {}: {} quality suits it ({})",
        plain(graphics),
        a.suits.name(),
        a.reason
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use Card::{Dedicated, Integrated, Software, Unknown};

    const GB: u64 = 1 << 30;

    fn arm(processor: &str, graphics: &str) -> Answer {
        judge(
            "",
            true,
            processor,
            Some((graphics, Integrated)),
            Some(16 * GB),
        )
    }

    fn x86(graphics: &str, kind: Card, gb: u64) -> Answer {
        judge("", false, "", Some((graphics, kind)), Some(gb * GB))
    }

    // Names as Geekbench's result pages list them: "Microsoft SQ3 @ 3.00 GHz"
    // (browser.geekbench.com/v6/cpu/baseline/4290620), its "Qualcomm(R)
    // Adreno(TM) 8cx Gen 3" (v6/compute/5369495), and the X Elite's two
    // (v6/compute/5457393). "Snapdragon(R) 8cx Gen 3" and "Apple M1" are the
    // owner's.
    const SQ3: [&str; 2] = [
        "Microsoft SQ3 @ 3.00 GHz",
        "Qualcomm(R) Adreno(TM) 8cx Gen 3",
    ];
    const ELITE: [&str; 2] = [
        "Snapdragon(R) X Elite - X1E78100 - Qualcomm(R) Oryon(TM) CPU",
        "Qualcomm(R) Adreno(TM) X1-85 GPU",
    ];

    #[test]
    fn an_sq3_is_low_power_and_an_x_elite_is_not() {
        for (names, low) in [(SQ3, true), (ELITE, false)] {
            let [processor, graphics] = names;
            // Both read, the processor alone, the graphics alone, and before
            // the graphics are open.
            assert_eq!(arm(processor, graphics).low_power, low);
            assert_eq!(arm(processor, "").low_power, low);
            assert_eq!(arm("", graphics).low_power, low);
            assert_eq!(judge("", true, processor, None, None).low_power, low);
            // Named by the maker alone, the graphics decide nothing.
            assert_eq!(arm(processor, "Qualcomm(R) Adreno(TM) GPU").low_power, low);
        }
        assert_eq!(arm(SQ3[0], "").reason, "Microsoft SQ3, low-power processor");
        assert_eq!(
            arm(ELITE[0], "").reason,
            "Snapdragon X Elite, high-performance processor"
        );
        // More memory does not make it another machine.
        let much = Some(32 * GB);
        assert!(judge("", true, SQ3[0], Some((SQ3[1], Integrated)), much).low_power);
    }

    /// The X Plus's name is Geekbench's (v6/cpu/15395000). Those of the SQ1,
    /// SQ2, 7c, 8c, 8cx Gen 2 and X2 follow the pattern of the ones that were
    /// looked up: no list of theirs was at hand.
    #[test]
    fn arm_processors() {
        for name in [
            "Microsoft SQ1 @ 3.0 GHz",
            "Microsoft SQ2 @ 3.15 GHz",
            "Snapdragon(R) 8cx Gen 3",
            "Snapdragon (TM) 8cx Gen 2 @ 3.15 GHz",
            "Snapdragon (TM) 7c @ 2.40 GHz",
            "Snapdragon 7c+ Gen 3",
            "Snapdragon (TM) 8c @ 2.46 GHz",
            "Raspberry Pi 4 0xd08 0x41",
        ] {
            assert!(judge("", true, name, None, None).low_power, "{name}");
        }
        for name in [
            "Apple M1",
            "Apple M5",
            "Snapdragon(R) X Plus - X1P64100 - Qualcomm(R) Oryon(TM) CPU",
            "Snapdragon(R) X2 Elite - X2E88100 - Qualcomm(R) Oryon(TM) CPU",
            // /proc/cpuinfo of one, as `cpuinfo_name` joins it (the numbers:
            // linux-arm-kernel, 2026-05, "Add compatible qcom,oryon-1-5").
            "0x51 0x001",
            "Neoverse-N1 0x41 0xd0c",
            "Ampere(R) Altra(R) Processor",
        ] {
            assert!(!judge("", true, name, None, None).low_power, "{name}");
        }
        // An Adreno of no known model with a processor of no known name.
        let a = arm("", "Qualcomm(R) Adreno(TM) GPU");
        assert!(a.low_power && a.reason.contains("not known"), "{a:?}");
        assert!(!arm("", "Apple M1").low_power);
        assert!(!judge("", true, "", Some(("NVIDIA RTX A4000", Dedicated)), None).low_power);
    }

    /// AMD's names are libdrm's (`amdgpu.ids`, 2.4.125), Intel's those of
    /// Mesa's Vulkan driver (25.2.8), which are the Windows driver's with the
    /// chip in brackets.
    #[test]
    fn x86_goes_by_its_graphics() {
        for name in [
            "Intel(R) HD Graphics 520 (SKL GT2)",
            "Intel(R) UHD Graphics 620 (KBL GT2)",
            "Intel(R) UHD Graphics 620",
            "Intel(R) UHD Graphics 770 (ADL-S GT1)",
            "AMD Radeon 610M (RADV RAPHAEL_MENDOCINO)",
        ] {
            assert!(x86(name, Integrated, 32).low_power, "{name}");
        }
        for name in [
            "Intel(R) Arc(tm) Graphics (MTL)",
            "Intel(R) Arc(TM) 140V GPU (16GB)",
            "AMD Radeon 680M (RADV REMBRANDT)",
            "AMD Radeon 780M Graphics (RADV PHOENIX)",
            "AMD Radeon(TM) 890M Graphics",
            "Radeon 8060S Graphics",
        ] {
            assert!(!x86(name, Integrated, 8).low_power, "{name}");
        }
        assert_eq!(
            x86("Intel(R) UHD Graphics 620 (KBL GT2)", Integrated, 16).reason,
            "Intel UHD Graphics 620, low-power graphics"
        );
        // The card Fio draws with, whatever else is built in.
        assert!(!x86("NVIDIA GeForce GTX 1650", Dedicated, 8).low_power);
        assert!(!x86("NVIDIA GeForce GTX 1650/PCIe/SSE2", Unknown, 8).low_power);
        // In no row: by the memory, and it says so.
        for (gb, low) in [(8, true), (16, false)] {
            for name in ["AMD Radeon(TM) Graphics", "Intel(R) Iris(R) Xe Graphics"] {
                let a = x86(name, Integrated, gb);
                assert_eq!(a.low_power, low, "{name}");
                assert!(a.reason.contains("not known"), "{a:?}");
                let suits = [Quality::Medium, Quality::Low][usize::from(low)];
                assert_eq!(a.suits, suits, "{name}");
            }
        }
    }

    /// The answers there were: before the graphics are open, with software
    /// graphics, and where FIO_ARM_MODE says.
    #[test]
    fn what_stays_as_it_was() {
        let detected = answer(false, "x64/x86 processor detected");
        let llvmpipe = "llvmpipe (LLVM 20.1.2, 256 bits)";
        assert_eq!(judge("", false, "", None, None), detected);
        // (The machine is what it was; but what the processor draws, it draws
        // slowly.)
        let drawn = x86(llvmpipe, Software, 4);
        assert_eq!((drawn.low_power, drawn.suits), (false, Quality::Low));
        assert!(drawn.reason.starts_with("no graphics card"), "{drawn:?}");
        let on_arm = |cpu| judge("", true, cpu, Some((llvmpipe, Software)), None);
        assert!(on_arm("0x41 0xd08").low_power && !on_arm("Neoverse-N1").low_power);
        let forced = |v: &str, card| judge(v, false, "", Some((card, Dedicated)), None);
        assert_eq!(
            forced(" ON", "NVIDIA GeForce RTX 4090"),
            answer(true, "forced by FIO_ARM_MODE")
        );
        assert_eq!(
            judge("0", true, SQ3[0], Some((SQ3[1], Integrated)), None),
            answer(false, "disabled by FIO_ARM_MODE")
        );
    }

    #[test]
    fn the_line_says_what_was_recognised_and_what_follows() {
        let l = line(&arm(SQ3[0], SQ3[1]), SQ3[0], SQ3[1]);
        assert!(l.starts_with("Microsoft SQ3, "), "{l}");
        assert!(
            l.ends_with(
                "Qualcomm Adreno 8cx Gen 3: Low quality suits it (Microsoft SQ3, low-power processor)"
            ),
            "{l}"
        );
        assert!(!low_power().reason.is_empty());
    }
}
