//! Parity of the two MT19937 generators with CPython's `random` and NumPy's
//! legacy `RandomState`.
//!
//! The values below are the published outputs of those libraries for the
//! seeds shown (CPython 3.x `random`, NumPy >= 1.17 legacy seeding, which
//! never changed). `diff/python/test_emit_ai_fixtures.py` writes longer
//! sequences; `tests/fixtures.rs` compares them when generated.

use fio_ai::rng::{pain_sound_index, NpRandomState, PyRandom, PAIN_SOUNDS};

#[test]
fn python_random_seed_1234_trace_play() {
    // tools/trace_play.py: random.seed(1234).
    let mut r = PyRandom::new(1234);
    assert_eq!(r.random(), 0.9664535356921388);
    assert_eq!(r.random(), 0.4407325991753527);
    assert_eq!(r.random(), 0.007491470058587191);
}

#[test]
fn python_random_other_seeds() {
    let mut r = PyRandom::new(42);
    assert_eq!(r.random(), 0.6394267984578837);
    assert_eq!(r.random(), 0.025010755222666936);
    assert_eq!(r.random(), 0.27502931836911926);
    assert_eq!(r.random(), 0.22321073814882275);
    let mut r = PyRandom::new(0);
    assert_eq!(r.random(), 0.8444218515250481);
    assert_eq!(r.random(), 0.7579544029403025);
    assert_eq!(r.random(), 0.420571580830845);
    // A negative seed is its absolute value (random_seed: abs(n)).
    let mut a = PyRandom::new(-42);
    let mut b = PyRandom::new(42);
    assert_eq!(a.random(), b.random());
}

#[test]
fn python_randint_and_large_seeds() {
    // random.seed(42); [random.randint(1, 10) for _ in range(5)]
    let mut r = PyRandom::new(42);
    let got: Vec<i64> = (0..5).map(|_| r.randint(1, 10)).collect();
    assert_eq!(got, [2, 1, 5, 4, 4]);
    // A seed wider than 32 bits uses all of its limbs: different streams.
    let mut a = PyRandom::new(1 << 32);
    let mut b = PyRandom::new(0);
    assert_ne!(a.random(), b.random());
}

#[test]
fn python_randbelow_is_rejection_on_bit_length() {
    // _randbelow(3): getrandbits(2) = word >> 30, redrawn while 3. The draw
    // sequence is therefore the top two bits of successive words.
    let mut r = PyRandom::new(1234);
    let mut words = fio_ai::rng::Mt19937::from_key(&[1234]);
    for _ in 0..200 {
        let got = pain_sound_index(&mut r);
        let want = loop {
            let v = (words.next_u32() >> 30) as usize;
            if v < 3 {
                break v;
            }
        };
        assert_eq!(got, want);
        assert!(got < PAIN_SOUNDS.len());
    }
}

#[test]
fn numpy_random_state_seed_1234_trace_play() {
    // tools/trace_play.py: np.random.seed(1234).
    let mut r = NpRandomState::new(1234);
    let want = [0.1915194503788923, 0.6221087710398319, 0.4377277390071145, 0.7853585837137692, 0.7799758081188035];
    for w in want {
        assert_eq!(r.random_sample(), w);
    }
}

#[test]
fn numpy_random_state_other_seeds() {
    let mut r = NpRandomState::new(0);
    assert_eq!(r.random_sample(), 0.5488135039273248);
    assert_eq!(r.random_sample(), 0.7151893663724195);
    assert_eq!(r.random_sample(), 0.6027633760716439);
    assert_eq!(r.random_sample(), 0.5448831829968969);
    let mut r = NpRandomState::new(42);
    assert_eq!(r.random_sample(), 0.3745401188473625);
    assert_eq!(r.random_sample(), 0.9507143064099162);
    assert_eq!(r.random_sample(), 0.7319939418114051);
}

#[test]
fn numpy_standard_normal_legacy_polar() {
    // np.random.seed(0); np.random.randn(3)
    let mut r = NpRandomState::new(0);
    assert_eq!(r.standard_normal(), 1.764052345967664);
    assert_eq!(r.standard_normal(), 0.4001572083672233);
    assert_eq!(r.standard_normal(), 0.9787379841057392);
}

#[test]
fn numpy_and_python_seed_differently() {
    // Same algorithm, different seeding: init_genrand vs init_by_array.
    let mut np = NpRandomState::new(1234);
    let mut py = PyRandom::new(1234);
    assert_ne!(np.random_sample(), py.random());
    // NumPy's integer seed *is* init_genrand: the raw words match
    // std::mt19937's for seed 5489.
    let mut np = NpRandomState::new(5489);
    let mut mt = fio_ai::rng::Mt19937::new(5489);
    for _ in 0..10 {
        assert_eq!(np.random_sample(), mt.next_f64());
    }
}

#[test]
fn shuffles_are_permutations_and_seeded() {
    let mut a: Vec<u32> = (0..256).collect();
    let mut b = a.clone();
    NpRandomState::new(7).shuffle(&mut a);
    NpRandomState::new(7).shuffle(&mut b);
    assert_eq!(a, b);
    let mut sorted = a.clone();
    sorted.sort();
    assert_eq!(sorted, (0..256).collect::<Vec<_>>());
    assert_ne!(a, sorted);
    let mut c: Vec<u32> = (0..256).collect();
    PyRandom::new(7).shuffle(&mut c);
    let mut cs = c.clone();
    cs.sort();
    assert_eq!(cs, sorted);
}

#[test]
fn uniform_and_choice_follow_lib_random() {
    let mut a = PyRandom::new(99);
    let mut b = PyRandom::new(99);
    let u = a.uniform(200.0, 1400.0);
    assert_eq!(u, 200.0 + (1400.0 - 200.0) * b.random());
    let items = ["human", "flying"];
    let mut a = PyRandom::new(5);
    let mut b = PyRandom::new(5);
    let c = *a.choice(&items);
    let i = (b.getrandbits(1)) as usize; // _randbelow(2): one bit, never rejected
    assert_eq!(c, items[i]);
}
