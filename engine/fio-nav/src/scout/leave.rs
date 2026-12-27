//! What a scout leaves: of all the spots it was at, a few nodes and links.

use super::*;

/// A node of the mesh as the scout has it.
#[derive(Clone, Copy, Debug)]
struct Post {
    foot: Foot,
    spot: u32,
    /// How far it is for.
    far: f64,
    /// Closer than this everything is seen from it.
    room: f64,
    /// It may still be moved: a corner of the scout's own.
    corner: bool,
}

/// Where each spot belongs.
#[derive(Clone, Copy, Debug)]
struct Owned {
    post: u32,
    far: f64,
    by: u32,
}

const NOBODY: Owned = Owned { post: u32::MAX, far: f64::INFINITY, by: u32::MAX };

/// The posts and the ways between them, while they are found.
struct Net {
    posts: Vec<Post>,
    /// By square of [`FAR`].
    near: HashMap<(i64, i64, i64), Vec<u32>>,
    ways: Vec<Vec<(u32, f64)>>,
    /// Between which, and how it was found.
    links: Vec<(u32, u32, How)>,
    /// Which are linked.
    known: HashSet<(u32, u32)>,
    /// The first post of a spot.
    of: HashMap<u32, u32>,
}

fn square(p: P3) -> (i64, i64, i64) {
    let [x, y, z] = p.map(|v| (v / FAR).floor() as i64);
    (x, y, z)
}

impl Net {
    fn add(&mut self, p: Post) -> u32 {
        let i = self.posts.len() as u32;
        self.near.entry(square(p.foot.at)).or_default().push(i);
        self.of.entry(p.spot).or_insert(i);
        self.posts.push(p);
        self.ways.push(Vec::new());
        i
    }

    /// The posts no more than [`FAR`] from a place, nearest first.
    fn round(&self, at: P3, within: f64) -> Vec<(f64, u32)> {
        let (x, y, z) = square(at);
        let mut all = Vec::new();
        for dx in -1..=1 {
            for dy in -1..=1 {
                for dz in -1..=1 {
                    let here = self.near.get(&(x + dx, y + dy, z + dz));
                    all.extend(here.into_iter().flatten().map(|&i| (distance(self.posts[i as usize].foot.at, at), i)));
                }
            }
        }
        all.retain(|a: &(f64, u32)| a.0 <= within);
        all.sort_unstable_by(|a, b| a.0.total_cmp(&b.0).then(a.1.cmp(&b.1)));
        all
    }

    fn link(&mut self, a: u32, b: u32, how: How) {
        if a == b || self.known.contains(&(a, b)) || (how == How::Walk && self.known.contains(&(b, a))) {
            return;
        }
        self.known.insert((a, b));
        self.links.push((a, b, how));
        let far = distance(self.posts[a as usize].foot.at, self.posts[b as usize].foot.at);
        self.ways[a as usize].push((b, far));
        if how == How::Walk {
            self.ways[b as usize].push((a, far));
        }
    }

    /// Whether there is a way from `a` to `b` no longer than `most`.
    fn goes(&self, a: u32, b: u32, most: f64) -> bool {
        let mut best: HashMap<u32, f64> = HashMap::from([(a, 0.0)]);
        let mut heap = BinaryHeap::from([(Reverse(Far(0.0)), a)]);
        while let Some((Reverse(Far(far)), i)) = heap.pop() {
            if i == b {
                return true;
            }
            if best.get(&i).is_some_and(|v| *v < far) {
                continue;
            }
            for &(to, by) in &self.ways[i as usize] {
                let far = far + by;
                if far <= most && best.get(&to).is_none_or(|v| far < *v) {
                    best.insert(to, far);
                    heap.push((Reverse(Far(far)), to));
                }
            }
        }
        false
    }
}

/// A length, to be put in order.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Far(f64);

impl Eq for Far {}

impl PartialOrd for Far {
    fn partial_cmp(&self, o: &Far) -> Option<std::cmp::Ordering> {
        Some(self.cmp(o))
    }
}

impl Ord for Far {
    fn cmp(&self, o: &Far) -> std::cmp::Ordering {
        self.0.total_cmp(&o.0)
    }
}

impl Scout<'_> {
    /// How far it is from each spot to the nearest thing in the way: over the
    /// spots, for one that walks; in the open air, for one that flies.
    fn room(&self) -> Vec<f64> {
        if self.body.flies() {
            return self.spots.iter().map(|s| self.scene.air(s.foot.at, &self.body)).collect();
        }
        let whole = 8;
        let mut room = vec![u32::MAX; self.spots.len()];
        let mut queue = VecDeque::new();
        for (i, s) in self.spots.iter().enumerate() {
            if s.ways.iter().filter(|w| w.1 == How::Walk).count() < whole {
                room[i] = 0;
                queue.push_back(i as u32);
            }
        }
        while let Some(i) = queue.pop_front() {
            for &(to, how) in &self.spots[i as usize].ways {
                if how == How::Walk && room[to as usize] == u32::MAX {
                    room[to as usize] = room[i as usize] + 1;
                    queue.push_back(to);
                }
            }
        }
        room.into_iter().map(|n| f64::from(n.min(1000)) * self.grid).collect()
    }

    /// Which post each spot belongs to: the nearest to walk to.
    fn owners(&self, net: &Net) -> Vec<Owned> {
        let mut all = vec![NOBODY; self.spots.len()];
        let mut heap = BinaryHeap::new();
        for (i, p) in net.posts.iter().enumerate() {
            let own = &mut all[p.spot as usize];
            if own.far > 0.0 {
                *own = Owned { post: i as u32, far: 0.0, by: u32::MAX };
                heap.push((Reverse(Far(0.0)), p.spot));
            }
        }
        while let Some((Reverse(Far(far)), i)) = heap.pop() {
            let own = all[i as usize];
            if own.far < far {
                continue;
            }
            let here = self.spots[i as usize].foot.at;
            for &(to, _) in self.spots[i as usize].ways.iter().filter(|w| w.1 == How::Walk) {
                let far = far + distance(here, self.spots[to as usize].foot.at);
                if far < all[to as usize].far {
                    all[to as usize] = Owned { post: own.post, far, by: i };
                    heap.push((Reverse(Far(far)), to));
                }
            }
        }
        all
    }

    /// Put what it found into `mesh`: the one it was made for.
    pub fn leave(&self, mesh: &mut Mesh, ids: &mut dyn UuidSource) -> Left {
        let room = self.room();
        let mut net = Net { posts: Vec::new(), near: HashMap::new(), ways: Vec::new(), links: Vec::new(), known: HashSet::new(), of: HashMap::new() };
        let post = |spot: u32, foot: Foot| {
            let near = room[spot as usize];
            Post { foot, spot, far: (near * 0.9).clamp(NEAR, FAR), room: near * 0.7, corner: false }
        };
        // ---- what the mesh has already ----
        let mut had: HashMap<u32, String> = HashMap::new();
        for n in &mesh.nodes {
            if let Some(spot) = self.beside(n.foot()) {
                let i = net.add(Post { room: 0.0, ..post(spot, n.foot()) });
                had.insert(i, n.id.clone());
            }
        }
        let place: HashMap<&str, u32> = had.iter().map(|(i, id)| (id.as_str(), *i)).collect();
        for l in &mesh.links {
            if let (Some(&a), Some(&b)) = (place.get(l.a.as_str()), place.get(l.b.as_str())) {
                net.link(a, b, if l.one_way { How::Down } else { How::Walk });
            }
        }
        let old = net.links.len();
        // ---- the ends of what is not walked ----
        for (i, s) in self.spots.iter().enumerate() {
            for &(to, how) in s.ways.iter().filter(|w| matches!(w.1, How::Ride(_) | How::Portal(_))) {
                let end = |net: &mut Net, spot: u32| {
                    let foot = self.spots[spot as usize].foot;
                    let same = net.of.get(&spot).copied();
                    same.unwrap_or_else(|| net.add(post(spot, foot)))
                };
                let (a, b) = (end(&mut net, i as u32), end(&mut net, to));
                net.link(a, b, how);
            }
        }
        // ---- where there is most room, for all that is seen from there ----
        let mut order: Vec<u32> = (0..self.spots.len() as u32).collect();
        order.sort_by_key(|&i| Reverse(Far(room[i as usize])));
        for i in order {
            let foot = self.spots[i as usize].foot;
            let seen = net.round(foot.at, FAR).into_iter().any(|(far, p)| {
                let p = &net.posts[p as usize];
                let level = || turn::rise(foot.up, foot.at, p.foot.at).abs() <= self.grid * 0.5;
                p.foot.up == foot.up && far <= p.far && ((far <= p.room && (self.body.flies() || level())) || self.both(p.foot, foot))
            });
            if !seen {
                net.add(post(i, foot));
            }
        }
        // ---- where two of them meet ----
        let own = self.owners(&net);
        // (Between which posts, and whether back too: the shortest.)
        let mut meet: BTreeMap<(bool, u32, u32), (f64, u32, u32)> = BTreeMap::new();
        for (i, s) in self.spots.iter().enumerate() {
            for &(to, how) in &s.ways {
                let (a, b) = (own[i], own[to as usize]);
                if a.post == b.post || a.post == u32::MAX || b.post == u32::MAX {
                    continue;
                }
                let down = match how {
                    How::Walk if a.post < b.post => false,
                    How::Down => true,
                    _ => continue,
                };
                let far = a.far + b.far + distance(s.foot.at, self.spots[to as usize].foot.at);
                let best = meet.entry((down, a.post, b.post)).or_insert((far, i as u32, to));
                if far < best.0 {
                    *best = (far, i as u32, to);
                }
            }
        }
        let mut meet: Vec<_> = meet.into_iter().collect();
        meet.sort_by(|a, b| (a.0 .0).cmp(&b.0 .0).then(a.1 .0.total_cmp(&b.1 .0)).then(a.0.cmp(&b.0)));
        for ((down, a, b), (far, one, other)) in meet {
            let most = if down { (far * ROUND_DOWN).max(far + ROUND_LEAST) } else { far * ROUND };
            if net.goes(a, b, most) {
                continue;
            }
            // From one to the other over the spots.
            let to_post = |mut i: u32| {
                let mut path = vec![i];
                while own[i as usize].by != u32::MAX {
                    i = own[i as usize].by;
                    path.push(i);
                }
                path
            };
            let mut path = to_post(one);
            path.reverse();
            path.extend(to_post(other));
            self.lay(&mut net, a, b, &path, down, &room);
        }
        self.more_room(&mut net, &room, old);
        // ---- into the mesh ----
        let before = (mesh.nodes.len(), mesh.links.len());
        let mut made = HashSet::new();
        let mut left = Left { full: self.spots.len() >= MOST_SPOTS, ..Default::default() };
        let mut linked = vec![false; net.posts.len()];
        for l in &net.links {
            (linked[l.0 as usize], linked[l.1 as usize]) = (true, true);
        }
        let several = net.posts.len() > 1;
        for (i, p) in net.posts.iter().enumerate() {
            // (One by itself in a corner of a room is nobody's way.)
            if !had.contains_key(&(i as u32)) && (linked[i] || !several) {
                let id = mesh.add_node(p.foot, ids);
                made.insert(id.clone());
                had.insert(i as u32, id);
            }
        }
        for &(a, b, how) in &net.links[old..] {
            let (Some(from), Some(to)) = (had.get(&a), had.get(&b)) else { continue };
            if mesh.link_between(from, to).is_some() {
                continue;
            }
            let Some(id) = mesh.add_link(from, to, ids) else { continue };
            let pair = Mesh {
                nodes: [a, b].iter().filter_map(|i| mesh.node(had.get(i)?).cloned()).collect(),
                links: Vec::new(),
                ..self.body.clone()
            };
            let Some(link) = mesh.link_mut(&id) else { continue };
            (link.a, link.b) = (from.clone(), to.clone());
            let new = match how {
                How::Portal(p) => Link { kind: LinkKind::Portal, object: self.scene.portals[p as usize].id.clone(), ..link.clone() },
                How::Ride(m) => Link { kind: LinkKind::Mover, object: self.scene.solids()[m as usize].id.clone(), ..link.clone() },
                How::Walk | How::Down => self.scene.read_link(&pair, link),
            };
            // (Never one that does not go.)
            if self.scene.link_works(&pair, &new) {
                *link = new;
            } else {
                mesh.remove_link(&id);
            }
        }
        crate::suggest::tidy(mesh, self.scene, &made, ids);
        self.scene.note_air(mesh, |n| made.contains(&n.id));
        left.nodes = mesh.nodes.len().saturating_sub(before.0);
        left.links = mesh.links.len().saturating_sub(before.1);
        left
    }

    /// Links from post `a` to `b` along `path`, as few as will do.
    fn lay(&self, net: &mut Net, a: u32, b: u32, path: &[u32], down: bool, room: &[f64]) {
        let foot = |i: usize| self.spots[path[i] as usize].foot;
        let last = path.len() - 1;
        let fits = |a: Foot, b: Foot| {
            if distance(a.at, b.at) > LONGEST {
                return false;
            }
            self.both(a, b) || (down && self.scene.fits(&self.body, a, b))
        };
        let end = net.posts[b as usize].foot;
        let (mut at, mut i) = (a, 0);
        while i < last {
            let from = net.posts[at as usize].foot;
            if fits(from, end) {
                return self.tie(net, at, b);
            }
            let far = (i + 1..last).rev().find(|&j| fits(from, foot(j)));
            let j = far.unwrap_or(i + 1);
            if j >= last {
                return self.tie(net, at, b);
            }
            // One that is there already, if it goes on from that.
            let next = foot(j + 1);
            let near = net.round(foot(j).at, self.grid * 2.5).into_iter().map(|n| n.1);
            let had = near.filter(|&n| n != at).find(|&n| {
                let n = net.posts[n as usize].foot;
                fits(from, n) && fits(n, next)
            });
            let to = had.unwrap_or_else(|| {
                let far = room[path[j] as usize];
                net.add(Post { foot: foot(j), spot: path[j], far: NEAR, room: far * 0.7, corner: true })
            });
            self.tie(net, at, to);
            (at, i) = (to, j);
        }
    }

    fn tie(&self, net: &mut Net, a: u32, b: u32) {
        let (from, to) = (net.posts[a as usize].foot, net.posts[b as usize].foot);
        // (Into other gravity and back is there and back, too.)
        let back = self.both(from, to) || (from.up != to.up && self.scene.fits(&self.body, from, to) && self.scene.fits(&self.body, to, from));
        net.link(a, b, if back { How::Walk } else { How::Down });
    }

    /// Each corner a little out of it, where all its links still go.
    fn more_room(&self, net: &mut Net, room: &[f64], old: usize) {
        let mut of: Vec<Vec<usize>> = vec![Vec::new(); net.posts.len()];
        for (k, l) in net.links.iter().enumerate().skip(old) {
            of[l.0 as usize].push(k);
            of[l.1 as usize].push(k);
        }
        for i in 0..net.posts.len() {
            if !net.posts[i].corner {
                continue;
            }
            // Those round it, up to two spots away.
            let was = net.posts[i].spot;
            let walk = |i: u32| self.spots[i as usize].ways.iter().filter(|w| w.1 == How::Walk).map(|w| w.0);
            let mut round: Vec<u32> = walk(was).flat_map(|n| walk(n).chain([n])).collect();
            round.sort_unstable();
            round.dedup();
            round.retain(|&n| room[n as usize] > room[was as usize]);
            round.sort_by_key(|&n| Reverse(Far(room[n as usize])));
            // (Never on top of another.)
            let alone = |n: u32| net.round(self.spots[n as usize].foot.at, self.body.wide).iter().all(|o| o.1 as usize == i);
            let better = round.into_iter().filter(|&n| alone(n)).take(6).find(|&n| {
                let foot = self.spots[n as usize].foot;
                of[i].iter().all(|&k| {
                    let (a, b, how) = net.links[k];
                    let (a, b) = (a as usize, b as usize);
                    let from = if a == i { foot } else { net.posts[a].foot };
                    let to = if b == i { foot } else { net.posts[b].foot };
                    match how {
                        How::Walk if from.up == to.up => self.both(from, to),
                        How::Walk => self.scene.fits(&self.body, from, to) && self.scene.fits(&self.body, to, from),
                        _ => self.scene.fits(&self.body, from, to),
                    }
                })
            });
            if let Some(n) = better {
                (net.posts[i].spot, net.posts[i].foot) = (n, self.spots[n as usize].foot);
            }
        }
    }
}
