//! Matches as between two real machines: two programs, each in its own time,
//! and what one system recorded played on another.

use super::*;

const PATIENCE: Duration = Duration::from_secs(120);

fn chunks(all: &[Vec<u8>]) -> Vec<u8> {
    let of = |c: &Vec<u8>| [&(c.len() as u32).to_le_bytes()[..], c].concat();
    all.iter().flat_map(of).collect()
}

fn unchunked(mut from: &[u8]) -> Vec<Vec<u8>> {
    let mut all = Vec::new();
    while let Some((n, rest)) = from.split_first_chunk() {
        let (chunk, rest) = rest.split_at(u32::from_le_bytes(*n) as usize);
        all.push(chunk.to_vec());
        from = rest;
    }
    all
}

/// What the world of the match that runs came to here, and when.
fn digests(d: &Desk) -> BTreeMap<u64, Digest> {
    let play = &d.app.net.play;
    let own = play.digests.iter().filter(|x| x.0 == play.epoch);
    own.map(|(_, n, d)| (*n, *d)).collect()
}

fn digests_said(all: &BTreeMap<u64, Digest>) -> Vec<u8> {
    let one = |(n, d): (&u64, &Digest)| {
        let mut b = n.to_le_bytes().to_vec();
        d.iter().for_each(|p| b.extend(p.to_le_bytes()));
        b
    };
    all.iter().flat_map(one).collect()
}

fn digests_heard(bytes: &[u8]) -> BTreeMap<u64, Digest> {
    const PARTS: usize = fio_sim::together::PARTS.len();
    let one = |b: &[u8]| {
        let mut d = Digest::default();
        for (p, b) in d.iter_mut().zip(b[8..].chunks_exact(4)) {
            *p = u32::from_le_bytes(b.try_into().unwrap());
        }
        (u64::from_le_bytes(b[..8].try_into().unwrap()), d)
    };
    bytes.chunks_exact(8 + 4 * PARTS).map(one).collect()
}

/// How many are in both; what differs first, if anything does.
fn compared(a: &BTreeMap<u64, Digest>, b: &BTreeMap<u64, Digest>) -> Result<usize, String> {
    let mut both = 0;
    for (at, d) in a {
        let Some(other) = b.get(at) else { continue };
        let parts = fio_sim::together::differs(d, other);
        if !parts.is_empty() {
            return Err(format!("{parts:?} at tick {at}, after {both} the same"));
        }
        both += 1;
    }
    Ok(both)
}

/// A match of `minutes` with six bots between two machines here: what came to
/// the guest, and what the host's world came to.
fn recorded(tag: &str, arena: Option<&str>, minutes: f64) -> Vec<u8> {
    let (mut a, mut b) = two_with_the_game(tag, |p| p);
    let epoch = the_match_begins(&mut [&mut a, &mut b], arena, 6);
    let mut hands = [Hand(31), Hand(97)];
    let until = ran(&a) + (minutes * 3600.0) as u64;
    let end = Instant::now() + 4 * PATIENCE;
    while ran(&a) < until {
        hands[0].plays(&mut a.app);
        hands[1].plays(&mut b.app);
        frame(&mut [&mut a, &mut b]);
        let on = b.app.playing() && a.app.net.play.epoch == epoch;
        assert!(on, "{}\n{}", b.app.ui.status, warnings(&a));
        assert!(Instant::now() < end, "{} {}", ran(&a), ran(&b));
    }
    agree(&a, &b);
    let mut all = vec![digests_said(&digests(&a))];
    all.append(&mut b.app.net.play.came);
    chunks(&all)
}

/// The same match as this machine makes it of what was recorded: how many
/// digests are what they were there.
fn plays_the_recorded(tag: &str, record: &[u8]) -> Result<usize, String> {
    let mut all = unchunked(record).into_iter();
    let there = digests_heard(&all.next().ok_or("nothing was recorded")?);
    let begin = all.next().and_then(|b| unpacked(&b, MOST));
    let begin = begin.and_then(Begin::heard).ok_or("no beginning")?;
    let epoch = begin.epoch;
    let hall = hall();
    let mut d = Desk::new(tag, "Cleo", &[("Hall", &hall)]);
    has_the_game(&d);
    host(&mut d);
    d.app.begin_shared(begin);
    if !d.app.playing() {
        return Err(format!("{}\n{}", d.app.ui.status, warnings(&d)));
    }
    // (It is nobody's guest: the packets are all there is.)
    d.app.net.play.side = Some(Side::Follow(Box::new(Following {
        follow: Follow::new(epoch),
        clock: 0.0,
        ready: false,
        sent: Instant::now(),
        heard: Instant::now(),
    })));
    let mut still = 0;
    while still < 600 {
        let waiting = |d: &Desk| {
            let play = d.app.session.as_ref().unwrap();
            play.together.as_ref().unwrap().waiting()
        };
        if waiting(&d) < 4 {
            d.app.net.play.inbox.extend(all.next().map(|p| (0, p)));
        }
        let was = ran(&d);
        d.app.play_frame(TICK_DT);
        d.app.sim_home();
        still = if ran(&d) == was && all.len() == 0 {
            still + 1
        } else {
            0
        };
    }
    let same = compared(&there, &digests(&d))?;
    match same + 3 > there.len() && same > 3 {
        true => Ok(same),
        false => Err(format!("{same} of {} came to be", there.len())),
    }
}

/// A match is what the host's packets say, and nothing else of the machine it
/// is played on. For other systems it is left in the folder `FIO_CROSS_OUT`,
/// and then it is a longer one.
#[test]
fn a_recorded_match_is_the_same_match() {
    let _one = crate::files_tests::one_package();
    let out = std::env::var_os("FIO_CROSS_OUT").map(PathBuf::from);
    for (tag, arena) in [("dm", None), ("ctf", Some("CTF TUNNEL"))] {
        let minutes = if out.is_some() { 2.0 } else { 0.25 };
        let record = recorded(&format!("record-{tag}"), arena, minutes);
        let same = plays_the_recorded(&format!("again-{tag}"), &record);
        println!("{tag}: {} bytes, {same:?} digests the same", record.len());
        if let Some(out) = &out {
            std::fs::create_dir_all(out).unwrap();
            std::fs::write(out.join(format!("{tag}.match")), &record).unwrap();
        }
        assert!(same.is_ok(), "{tag}: {same:?}");
    }
}

/// Those that Fio recorded on Windows, a Mac and Linux, in the folders of
/// `FIO_CROSS_IN`, are here what they were there.
#[test]
fn a_match_from_another_system_is_the_same_match() {
    let Some(from) = std::env::var_os("FIO_CROSS_IN") else {
        return;
    };
    let _one = crate::files_tests::one_package();
    let mut bad = Vec::new();
    let mut n = 0;
    for dir in std::fs::read_dir(from).unwrap().flatten() {
        for tag in ["dm", "ctf"] {
            let file = dir.path().join(format!("{tag}.match"));
            let Ok(record) = std::fs::read(&file) else {
                continue;
            };
            let came = plays_the_recorded(&format!("from-{n}"), &record);
            println!("{}: {came:?} digests the same", file.display());
            n += 1;
            bad.extend(came.err().map(|e| format!("{}: {e}", file.display())));
        }
    }
    assert!(n > 0 && bad.is_empty(), "of {n}:\n{}", bad.join("\n"));
}

/// Files by which the two programs know how far the other is.
fn wait_for(file: &Path, more: Duration, mut meanwhile: impl FnMut()) -> Vec<u8> {
    let end = Instant::now() + PATIENCE + more;
    loop {
        if let Ok(bytes) = std::fs::read(file) {
            return bytes;
        }
        assert!(Instant::now() < end, "no {}", file.display());
        meanwhile();
    }
}

fn leaves(file: &Path, bytes: &[u8]) {
    let part = file.with_extension("part");
    std::fs::write(&part, bytes).unwrap();
    std::fs::rename(part, file).unwrap();
}

/// One of the two programs of the test below, by `FIO_LAN_PART`.
#[test]
fn one_program_of_two() {
    let var = |n: &str| std::env::var(n).ok();
    let (Some(part), Some(dir)) = (var("FIO_LAN_PART"), var("FIO_LAN_DIR").map(PathBuf::from))
    else {
        return;
    };
    let _one = crate::files_tests::one_package();
    let minutes: f64 = var("FIO_LAN_MINUTES").unwrap().parse().unwrap();
    let arena = var("FIO_LAN_ARENA");
    let hall = hall();
    let mut d = Desk::new(&format!("two-{part}"), &part, &[("Hall", &hall)]);
    has_the_game(&d);
    d.real = Some(Instant::now());
    let seed = var("FIO_LAN_SEED")
        .and_then(|s| s.parse().ok())
        .unwrap_or(1u64);
    let mut hand = Hand(seed * 0x9E37_79B9 + part.len() as u64);
    if part == "host" {
        let port = host(&mut d);
        leaves(&dir.join("port"), port.to_string().as_bytes());
        until("a guest", &mut [&mut d], |d| {
            !d[0].app.net.play.friends.is_empty()
        });
        let file = d.root.join("packages/Multiplayer.fiopak");
        d.app.play_package(&file);
        until("the package is open", &mut [&mut d], |d| {
            d[0].app.package.is_some()
        });
        let epoch = the_match_begins(&mut [&mut d], arena.as_deref(), 6);
        let ticks = ran(&d) + (minutes * 3600.0) as u64;
        let end = Instant::now() + Duration::from_secs_f64(minutes * 90.0) + PATIENCE;
        while ran(&d) < ticks {
            hand.plays(&mut d.app);
            frame(&mut [&mut d]);
            assert!(
                Instant::now() < end && d.app.playing(),
                "{}",
                d.app.ui.status
            );
            let play = &d.app.net.play;
            assert_eq!(
                (play.epoch, play.seats.len()),
                (epoch, 2),
                "{}",
                warnings(&d)
            );
        }
        let rows = fighters(&mut d);
        println!("{rows:?}");
        assert_eq!(rows.iter().filter(|r| r.bot).count(), 6);
        leaves(&dir.join("host"), &digests_said(&digests(&d)));
        // (The guest is still in it.)
        wait_for(&dir.join("guest"), Duration::ZERO, || frame(&mut [&mut d]));
    } else {
        let port = wait_for(&dir.join("port"), Duration::ZERO, || {
            std::thread::sleep(Duration::from_millis(20))
        });
        let mut port: u16 = String::from_utf8(port).unwrap().parse().unwrap();
        if let Some(lost) = var("FIO_LAN_LOST") {
            let ms = Duration::from_millis;
            port = bad_way(port, lost.parse().unwrap(), ms(8), ms(12));
        }
        join(&mut d, port);
        let mut most = 0;
        let lasts = Duration::from_secs_f64(minutes * 90.0);
        wait_for(&dir.join("host"), lasts, || {
            if d.app.playing() {
                hand.plays(&mut d.app);
            }
            frame(&mut [&mut d]);
            let play = d.app.session.as_ref().and_then(|s| s.together.as_ref());
            most = most.max(play.map_or(0, |t| t.waiting()));
        });
        println!("{} ticks, at most {most} frames waited", ran(&d));
        leaves(&dir.join("guest"), &digests_said(&digests(&d)));
    }
}

/// Two programs with nothing between them but UDP, each in the time it takes,
/// play one match. Longer ones: `FIO_LAN_MINUTES`; packets lost in a hundred:
/// `FIO_LAN_LOST`.
#[test]
fn two_programs_play_one_match() {
    let minutes = std::env::var("FIO_LAN_MINUTES").unwrap_or("0.2".into());
    for (tag, arena) in [("dm", None), ("ctf", Some("CTF TUNNEL"))] {
        let dir = std::env::temp_dir().join(format!("fio-two-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let start = |part: &str| {
            let mut c = std::process::Command::new(std::env::current_exe().unwrap());
            c.args(["one_program_of_two", "--nocapture"])
                .env("FIO_LAN_PART", part)
                .env("FIO_LAN_DIR", &dir)
                .env("FIO_LAN_MINUTES", &minutes)
                .stdout(std::process::Stdio::piped())
                .stderr(std::process::Stdio::piped());
            if let Some(arena) = arena {
                c.env("FIO_LAN_ARENA", arena);
            }
            c.spawn().unwrap()
        };
        let both = ["host", "guest"].map(|part| (part, start(part)));
        // (Each one's words are read as they come, so that neither waits.)
        let said =
            both.map(|(part, c)| (part, std::thread::spawn(|| c.wait_with_output().unwrap())));
        for (part, said) in said {
            let o = said.join().unwrap();
            let text = [o.stdout, o.stderr].map(|t| String::from_utf8_lossy(&t).into_owned());
            let own = |l: &&str| l.contains("ticks,") || l.contains("Row {");
            text[0]
                .lines()
                .filter(own)
                .for_each(|l| println!("{tag} {part}: {l}"));
            assert!(o.status.success(), "{tag} {part}: {}\n{}", text[0], text[1]);
        }
        let [host, guest] =
            ["host", "guest"].map(|p| digests_heard(&std::fs::read(dir.join(p)).unwrap()));
        let same = compared(&host, &guest);
        println!("{tag}: {minutes} minutes, {same:?} digests the same");
        let least = minutes.parse::<f64>().unwrap() * 60.0 - 4.0;
        assert!(
            same.as_ref().is_ok_and(|n| *n as f64 >= least),
            "{tag}: {same:?}"
        );
        std::fs::remove_dir_all(dir).unwrap();
    }
}
