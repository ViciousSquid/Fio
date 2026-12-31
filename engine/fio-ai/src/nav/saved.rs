//! What a save keeps of the ways monsters are on, so that the play goes on
//! after a load as it would have, to the tick: besides each one's own way,
//! what the links' doors, movers and portals last said, the meshes as they
//! were made ready (which a large one may stay for some ticks after a link
//! was switched), and how far each search has come.
//!
//! Nodes and links are named by their UUIDs, each once, in `names`; all else
//! has their places in it. What is not there any more is left out, and whose
//! way that was looks again.

use super::*;
use fio_json::{Map, Value};
use fio_nav::route::Sides;

/// The nodes and links named so far.
#[derive(Default)]
struct Names {
    all: Vec<Value>,
    places: HashMap<(usize, bool, u32), i64>,
}

impl Names {
    fn of(&mut self, id: &str, key: (usize, bool, u32)) -> Value {
        Value::Int(*self.places.entry(key).or_insert_with(|| {
            self.all.push(Value::from(id));
            self.all.len() as i64 - 1
        }))
    }

    /// (Null: it is [`NONE`].)
    fn node(&mut self, doc: &Navigation, mesh: usize, i: u32) -> Value {
        doc.meshes[mesh]
            .nodes
            .get(i as usize)
            .map_or(Value::Null, |n| self.of(&n.id, (mesh, true, i)))
    }

    fn link(&mut self, doc: &Navigation, mesh: usize, i: u32) -> Value {
        doc.meshes[mesh]
            .links
            .get(i as usize)
            .map_or(Value::Null, |l| self.of(&l.id, (mesh, false, i)))
    }
}

fn list(all: impl IntoIterator<Item = Value>) -> Value {
    Value::Array(all.into_iter().collect())
}

fn tick(t: u64) -> Value {
    Value::Int(t as i64)
}

/// The keys of `graph` as places among `keys`: what a graph made now is
/// compared, and changed, by.
fn sides(nav: &Nav, mesh: usize, graph: &Graph, keys: &[String]) -> BTreeMap<u32, Sides> {
    let mut all = graph.sides(&nav.joined[mesh]);
    if graph.keys != keys {
        let place: HashMap<&str, usize> = keys
            .iter()
            .enumerate()
            .map(|(i, k)| (k.as_str(), i))
            .collect();
        for (_, key) in all.values_mut().flatten().flatten().filter(|s| s.1 != 0) {
            *key = 1
                << place
                    .get(graph.keys[key.trailing_zeros() as usize].as_str())
                    .map_or(63, |&i| i.min(63));
        }
    }
    all
}

pub(super) fn save(nav: &Nav, world: &World) -> Map {
    let doc = &*nav.doc;
    let mut names = Names::default();
    let mut out = Map::new();
    let t = &world.things;
    // ---- everyone's own way ----
    let mut ways = Map::new();
    for r in 0..t.len() {
        let Some(f) = nav
            .follows
            .get(&t.handle(r))
            .filter(|_| !t.ids[r].is_empty())
        else {
            continue;
        };
        let mut o = Map::new();
        o.insert("mesh", Value::from(doc.meshes[f.mesh].id.as_str()));
        match &f.going {
            Going::AsEver => {}
            Going::Straight => drop(o.insert("straight", Value::Bool(true))),
            Going::Route {
                to,
                by,
                last,
                hops,
                at,
                ..
            } => {
                o.insert("to", names.node(doc, f.mesh, *to));
                o.insert("by", names.link(doc, f.mesh, *by));
                o.insert("last", names.node(doc, f.mesh, *last));
                o.insert(
                    "then",
                    list(
                        hops.iter()
                            .skip(*at as usize)
                            .map(|h| names.link(doc, f.mesh, h.link)),
                    ),
                );
            }
        }
        for (key, at) in [
            ("goal", f.goal),
            ("seen", f.seen),
            ("anchor", f.anchor),
            ("round", f.round.0),
        ] {
            o.insert(key, Value::vec3(at));
        }
        if f.goal_up != 0 {
            o.insert("goal_up", Value::Int(f.goal_up.into()));
        }
        if !f.asked[0].is_nan() {
            o.insert("asked", Value::vec3(f.asked));
        }
        o.insert("held", Value::Float(f.held));
        o.insert("rounds", Value::Float(f.round.1));
        if let Some(to) = f.stray.to {
            o.insert("stray", Value::vec3(to));
        }
        if f.stray.until > nav.tick {
            o.insert("stray_until", tick(f.stray.until));
        }
        let left = f.left.iter().filter(|l| l.1 > nav.tick);
        let left: Vec<Value> = left
            .map(|l| list([names.node(doc, f.mesh, l.0), tick(l.1), Value::vec3(l.2)]))
            .collect();
        if !left.is_empty() {
            o.insert("left", Value::Array(left.into_iter().collect()));
        }
        let tours = f.tours.iter().filter(|t| t.until > nav.tick);
        let tours: Vec<Value> = tours
            .map(|t| {
                list([
                    Value::vec3(t.to),
                    names.node(doc, f.mesh, t.by),
                    tick(t.until),
                    Value::Bool(t.on),
                ])
            })
            .collect();
        if !tours.is_empty() {
            o.insert("tours", list(tours));
        }
        for (key, at) in [("look", f.look), ("looked", f.looked), ("walked", f.walked)] {
            o.insert(key, tick(at));
        }
        let stale = f.version != nav.versions[usize::from(!monster_opens_doors(&t.props[r]))];
        for (key, _) in [("counted", f.counted), ("stale", stale)]
            .into_iter()
            .filter(|(_, is)| *is)
        {
            o.insert(key, Value::Bool(true));
        }
        ways.insert(&*t.ids[r], Value::Object(o));
    }
    out.insert("tick", tick(nav.tick));
    out.insert("spent", Value::Bool(nav.work == 0));
    out.insert(
        "gone",
        Value::Int((nav.follows.len() - ways.len() + nav.gone) as i64),
    );
    out.insert("ways", Value::Object(ways));
    // ---- what was seen ----
    out.insert(
        "closed",
        list(
            nav.closed
                .iter()
                .map(|c| list([names.link(doc, c.0, c.1), tick(c.2)])),
        ),
    );
    let gate = |(kind, object, now, _): &(LinkKind, String, Now, Vec<(u32, u32)>)| {
        let now = match now {
            Now::Open => Value::from("open"),
            Now::Shut => Value::from("shut"),
            Now::Door { opens, open, key } => list([
                Value::Bool(*opens),
                Value::Bool(*open),
                Value::from(key.as_str()),
            ]),
        };
        list([
            Value::Bool(*kind == LinkKind::Door),
            Value::from(object.as_str()),
            now,
        ])
    };
    out.insert("gates", list(nav.gates.iter().map(gate)));
    let trip = |t: &Option<(P3, P3, f64)>| {
        t.map_or(Value::Null, |(from, to, cost)| {
            list([Value::vec3(from), Value::vec3(to), Value::Float(cost)])
        })
    };
    let called = |t: &Option<Trip>| {
        t.map_or(Value::Null, |t| {
            list([
                Value::Int(t.from as i64),
                Value::Int(t.to as i64),
                Value::Float(t.cost),
            ])
        })
    };
    let mut trips = Vec::new();
    for (m, all) in nav.trips.iter().enumerate() {
        for (i, t) in all
            .iter()
            .enumerate()
            .filter_map(|(i, t)| Some((i, t.as_ref()?)))
        {
            trips.push(list([
                names.link(doc, m, i as u32),
                trip(&t.line[0]),
                trip(&t.line[1]),
                called(&t.called[0]),
                called(&t.called[1]),
            ]));
        }
    }
    out.insert("trips", list(trips));
    let portal = |p: &Portal| {
        let to = p.to.as_deref().map_or(Value::Null, Value::from);
        list([
            Value::from(p.id.as_str()),
            Value::from(p.name.as_str()),
            to,
            Value::Bool(p.on),
            Value::Float(p.width),
            Value::Float(p.height),
        ])
    };
    out.insert("portals", list(nav.portals.iter().map(portal)));
    if let Some(pulls) = &nav.pulls {
        let pull = |p: &Option<Pull>| {
            p.map_or(Value::Null, |p| {
                list([Value::Int(p.up.into()), Value::Bool(p.adrift)])
            })
        };
        out.insert("pulls", list(pulls.iter().map(pull)));
        let mut aloft = Vec::new();
        for (m, nodes) in nav.aloft.iter().enumerate() {
            let mut nodes: Vec<u32> = nodes.iter().copied().collect();
            nodes.sort_unstable();
            aloft.extend(nodes.into_iter().map(|i| names.node(doc, m, i)));
        }
        out.insert("aloft", list(aloft));
    }
    // ---- what was worked out ----
    let mut graphs = Vec::new();
    for (&(m, can), r) in nav.ready.iter().filter(|(_, r)| !r.over(nav.tick + 1)) {
        let mut o = Map::new();
        o.insert("mesh", Value::from(doc.meshes[m].id.as_str()));
        o.insert("opens", Value::Bool(can.opens));
        if can.calls {
            o.insert("calls", Value::Bool(true));
        }
        o.insert("made", tick(r.made));
        if r.old {
            // It is as things were: where that is not as they are.
            let now = nav.graph(m, can);
            let (was, is) = (
                r.graph.sides(&nav.joined[m]),
                sides(nav, m, &now, &r.graph.keys),
            );
            let side = |s: &Option<(f64, Keys)>| {
                s.map_or(Value::Null, |(cost, key)| {
                    list([
                        Value::Float(cost),
                        Value::Int(if key == 0 {
                            -1
                        } else {
                            key.trailing_zeros().into()
                        }),
                    ])
                })
            };
            let mut links = Vec::new();
            for i in was
                .keys()
                .chain(is.keys().filter(|i| !was.contains_key(i)))
                .filter(|i| was.get(i) != is.get(i))
            {
                let s = was.get(i).copied().unwrap_or_default();
                links.push(list([names.link(doc, m, *i), side(&s[0]), side(&s[1])]));
            }
            let other = (0..now.node_on.len()).filter(|&i| now.node_on[i] != r.graph.node_on[i]);
            o.insert("old", Value::Bool(true));
            o.insert(
                "keys",
                list(r.graph.keys.iter().map(|k| Value::from(k.as_str()))),
            );
            o.insert("nodes", list(other.map(|i| names.node(doc, m, i as u32))));
            o.insert("links", list(links));
        }
        // In the order they were last asked for.
        let mut searches: Vec<_> = r.ways.iter().collect();
        searches.sort_by_key(|(_, (asked, _))| *asked);
        let search = |(&((x, y, z), keys), (_, s)): (&(Square, Keys), &(u64, Search))| {
            let (ends, looked) = s.so_far();
            let ends = ends
                .iter()
                .map(|&(far, end)| list([names.node(doc, m, end), Value::Float(far)]))
                .collect::<Vec<_>>();
            list([
                list([x, y, z].map(Value::Int)),
                Value::Int(keys as i64),
                Value::Int(looked.into()),
                list(ends),
            ])
        };
        o.insert(
            "searches",
            list(searches.into_iter().map(search).collect::<Vec<_>>()),
        );
        graphs.push(Value::Object(o));
    }
    out.insert("graphs", list(graphs));
    out.insert("names", Value::Array(names.all));
    out
}

/// The nodes and links of the map by the places a save has them under.
struct Places<'a> {
    names: Vec<&'a str>,
    /// Per mesh: its nodes, and its links.
    of: Vec<[HashMap<&'a str, u32>; 2]>,
}

impl Places<'_> {
    fn find(&self, mesh: usize, link: bool, v: Option<&Value>) -> Option<u32> {
        let name = self.names.get(usize::try_from(v?.as_i64()?).ok()?)?;
        self.of[mesh][usize::from(link)].get(name).copied()
    }

    fn node(&self, mesh: usize, v: Option<&Value>) -> Option<u32> {
        self.find(mesh, false, v)
    }

    fn link(&self, mesh: usize, v: Option<&Value>) -> Option<u32> {
        self.find(mesh, true, v)
    }

    /// A node of any mesh.
    fn some_node(&self, v: Option<&Value>) -> Option<(usize, u32)> {
        (0..self.of.len()).find_map(|m| Some((m, self.node(m, v)?)))
    }

    /// A link of any mesh.
    fn some_link(&self, v: Option<&Value>) -> Option<(usize, u32)> {
        (0..self.of.len()).find_map(|m| Some((m, self.link(m, v)?)))
    }
}

fn int(v: Option<&Value>) -> u64 {
    v.and_then(Value::as_i64).unwrap_or(0).clamp(0, 1 << 52) as u64
}

fn number(v: Option<&Value>) -> Option<f64> {
    v?.as_f64().filter(|v| v.is_finite())
}

fn vec3(v: Option<&Value>) -> Option<P3> {
    v?.as_vec3().filter(|v| v.iter().all(|c| c.is_finite()))
}

fn string(v: Option<&Value>) -> &str {
    v.and_then(Value::as_str).unwrap_or("")
}

fn is(v: Option<&Value>) -> bool {
    v.is_some_and(Value::truthy)
}

fn rows<'a>(m: &'a Map, key: &str) -> &'a [Value] {
    m.get(key).and_then(Value::as_array).map_or(&[], |a| &a[..])
}

pub(super) fn restore(nav: &mut Nav, world: &World, saved: &Map) {
    let doc = nav.doc.clone();
    let places = Places {
        names: rows(saved, "names")
            .iter()
            .map(|n| n.as_str().unwrap_or(""))
            .collect(),
        of: doc
            .meshes
            .iter()
            .map(|m| {
                let nodes = m
                    .nodes
                    .iter()
                    .enumerate()
                    .map(|(i, n)| (n.id.as_str(), i as u32))
                    .collect();
                [
                    nodes,
                    m.links
                        .iter()
                        .enumerate()
                        .map(|(i, l)| (l.id.as_str(), i as u32))
                        .collect(),
                ]
            })
            .collect(),
    };
    nav.tick = int(saved.get("tick"));
    nav.work = if is(saved.get("spent")) { 0 } else { WORK };
    nav.gone = int(saved.get("gone")).min(1 << 20) as usize;
    restore_seen(nav, saved, &places);
    restore_graphs(nav, saved, &places);
    // ---- everyone's own way ----
    for (id, o) in saved
        .get("ways")
        .and_then(Value::as_object)
        .into_iter()
        .flat_map(|w| w.iter())
    {
        let (Some(ObjectRef::Thing(h)), Some(o)) = (world.lookup_id(id), o.as_object()) else {
            continue;
        };
        let Some(mesh) = doc
            .meshes
            .iter()
            .position(|m| m.id == string(o.get("mesh")))
        else {
            continue;
        };
        let to = places.node(mesh, o.get("to"));
        let mut going = match nav.follows.remove(&h).map(|f| f.going) {
            Some(leg) => leg,
            None if is(o.get("straight")) => Going::Straight,
            None => match places.node(mesh, o.get("last")) {
                // (To a node that is not there any more: it looks again.)
                Some(last) if to.is_some() || o.get("to").is_some_and(Value::is_null) => {
                    Going::Route {
                        to: to.unwrap_or(NONE),
                        by: places.link(mesh, o.get("by")).unwrap_or(NONE),
                        last,
                        leg: None,
                        hops: Arc::new([]),
                        at: 0,
                    }
                }
                _ => Going::AsEver,
            },
        };
        if let Going::Route { to, leg, hops, .. } = &mut going {
            // The way on from there, as far as its links are there and one
            // leads to the next. (At its end it looks again.)
            let mut node = leg.as_ref().map_or(*to, |l| l.to);
            let hop = |v: &Value| {
                let link = places.link(mesh, Some(v))?;
                let (a, b) = nav.joined[mesh][link as usize]?;
                let to = if a == node {
                    b
                } else if b == node {
                    a
                } else {
                    return None;
                };
                node = to;
                Some(Hop { link, to })
            };
            *hops = rows(o, "then").iter().map_while(hop).collect();
        }
        let here = pos64(world, h);
        let opens = monster_opens_doors(props(world, h));
        let mut left = [(0, 0, here); LEFT_ALONE];
        let leaves = rows(o, "left").iter().filter_map(Value::as_array);
        for (l, v) in left.iter_mut().zip(leaves) {
            let node = match v.first() {
                None | Some(Value::Null) => NONE,
                // (One that is not there any more: nobody goes there.)
                node => match places.node(mesh, node) {
                    Some(n) => n,
                    None => continue,
                },
            };
            let until = int(v.get(1)).min(nav.tick + CLOSED_TICKS);
            *l = (node, until, vec3(v.get(2)).unwrap_or(here));
        }
        let tour = |t: &Value| {
            let t = t.as_array()?;
            Some(detours::Tour {
                to: vec3(t.first())?,
                by: places.node(mesh, t.get(1)).unwrap_or(NONE),
                until: int(t.get(2)).min(nav.tick + detours::KEEPS),
                on: is(t.get(3)),
            })
        };
        let tours = rows(o, "tours").iter().filter_map(tour);
        let follow = Follow {
            goal: vec3(o.get("goal")).unwrap_or(here),
            goal_up: int(o.get("goal_up")).min(5) as u8,
            asked: vec3(o.get("asked")).unwrap_or([f64::NAN; 3]),
            seen: vec3(o.get("seen")).unwrap_or(here),
            mesh,
            going,
            look: int(o.get("look")).min(nav.tick + CLOSED_TICKS),
            looked: int(o.get("looked")).min(nav.tick),
            walked: int(o.get("walked")).min(nav.tick),
            version: if is(o.get("stale")) {
                STALE
            } else {
                nav.versions[usize::from(!opens)]
            },
            anchor: vec3(o.get("anchor")).unwrap_or(here),
            held: number(o.get("held")).unwrap_or(0.0),
            round: (
                vec3(o.get("round")).unwrap_or(here),
                number(o.get("rounds")).unwrap_or(0.0),
            ),
            counted: is(o.get("counted")),
            stray: stray::Stretch {
                to: vec3(o.get("stray")),
                until: int(o.get("stray_until")).min(nav.tick + CLOSED_TICKS),
            },
            tours: tours.take(detours::TOURS).collect(),
            left,
        };
        nav.follows.insert(h, follow);
    }
}

/// What the doors, movers and portals last said: the next tick sees what has
/// changed since, as it would have.
fn restore_seen(nav: &mut Nav, saved: &Map, places: &Places) {
    for c in rows(saved, "closed").iter().filter_map(Value::as_array) {
        if let Some((mesh, link)) = places.some_link(c.first()) {
            nav.closed.push((mesh, link, int(c.get(1))));
        }
    }
    let mut gates = HashMap::new();
    for g in rows(saved, "gates").iter().filter_map(Value::as_array) {
        let now = match g.get(2) {
            Some(Value::Array(d)) => Now::Door {
                opens: is(d.first()),
                open: is(d.get(1)),
                key: string(d.get(2)).into(),
            },
            v if string(v) == "shut" => Now::Shut,
            _ => Now::Open,
        };
        gates.insert((is(g.first()), string(g.get(1))), now);
    }
    for (kind, object, now, _) in &mut nav.gates {
        if let Some(was) = gates.remove(&(*kind == LinkKind::Door, object.as_str())) {
            *now = was;
        }
    }
    let trip = |v: Option<&Value>| {
        let t = v?.as_array()?;
        Some((vec3(t.first())?, vec3(t.get(1))?, number(t.get(2))?))
    };
    for t in rows(saved, "trips").iter().filter_map(Value::as_array) {
        if let Some((mesh, link)) = places.some_link(t.first()) {
            let object = &nav.doc.meshes[mesh].links[link as usize].object;
            let stops = nav.services.get(object).map_or(0, |s| s.stops.len());
            let called = |v: Option<&Value>| {
                let t = v?.as_array()?;
                let stop = |i: usize| Some(int(Some(t.get(i)?)) as usize).filter(|s| *s < stops);
                Some(Trip {
                    from: stop(0)?,
                    to: stop(1)?,
                    cost: number(t.get(2))?,
                })
            };
            let all = Trips {
                line: [trip(t.get(1)), trip(t.get(2))],
                called: [called(t.get(3)), called(t.get(4))],
            };
            nav.trips[mesh][link as usize] = Some(all);
        }
    }
    let portal = |p: &Value| {
        let p = p.as_array()?;
        // (Where it is, the next look says.)
        let (to, size) = (string(p.get(2)), |at| number(p.get(at)).unwrap_or(0.0));
        Some(Portal {
            id: string(p.first()).into(),
            name: string(p.get(1)).into(),
            pos: [0.0; 3],
            normal: [0.0, 0.0, 1.0],
            to: (!to.is_empty()).then(|| to.into()),
            on: is(p.get(3)),
            width: size(4),
            height: size(5),
        })
    };
    nav.portals = rows(saved, "portals").iter().filter_map(portal).collect();
    if saved.get("pulls").is_some() {
        let pull = |(volume, p): (usize, &Value)| {
            let p = p.as_array()?;
            Some(Pull {
                up: int(p.first()).min(5) as u8,
                volume: Some(volume),
                adrift: is(p.get(1)),
            })
        };
        let all = rows(saved, "pulls").iter().enumerate();
        nav.pulls = Some(all.map(pull).collect());
        nav.aloft.iter_mut().for_each(HashSet::clear);
        for v in rows(saved, "aloft") {
            if let Some((mesh, node)) = places.some_node(Some(v)) {
                nav.aloft[mesh].insert(node);
            }
        }
    }
}

/// The meshes made ready, and the searches over them.
fn restore_graphs(nav: &mut Nav, saved: &Map, places: &Places) {
    for o in rows(saved, "graphs").iter().filter_map(Value::as_object) {
        let Some(m) = nav
            .doc
            .meshes
            .iter()
            .position(|m| m.id == string(o.get("mesh")))
        else {
            continue;
        };
        let old = is(o.get("old"));
        let can = Can {
            opens: is(o.get("opens")),
            calls: is(o.get("calls")),
        };
        let mut graph = nav.graph(m, can);
        if old {
            let keys: Vec<String> = rows(o, "keys")
                .iter()
                .map(|k| string(Some(k)).into())
                .collect();
            let mut all = sides(nav, m, &graph, &keys);
            for l in rows(o, "links").iter().filter_map(Value::as_array) {
                let Some(link) = places.link(m, l.first()) else {
                    continue;
                };
                let side = |v: Option<&Value>| {
                    let s = v?.as_array()?;
                    let key = s.get(1)?.as_i64()?;
                    Some((
                        number(s.first())?.max(0.0),
                        if key < 0 { 0 } else { 1 << key.min(63) },
                    ))
                };
                all.insert(link, [side(l.get(1)), side(l.get(2))]);
            }
            for i in rows(o, "nodes")
                .iter()
                .filter_map(|n| places.node(m, Some(n)))
            {
                graph.node_on[i as usize] ^= true;
            }
            graph.keys = keys;
            graph = graph.with_sides(&nav.joined[m], &all);
        }
        let mut ways = BTreeMap::new();
        for s in rows(o, "searches")
            .iter()
            .filter_map(Value::as_array)
            .take(KEPT_MOST)
        {
            let Some([x, y, z]) = s.first().and_then(Value::as_array).and_then(|q| {
                <[i64; 3]>::try_from(q.iter().filter_map(Value::as_i64).collect::<Vec<_>>()).ok()
            }) else {
                continue;
            };
            let keys = s.get(1).and_then(Value::as_i64).unwrap_or(0) as u64;
            let end = |e: &Value| {
                let e = e.as_array()?;
                Some((number(e.get(1))?.max(0.0), places.node(m, e.first())?))
            };
            let ends: Vec<(f64, u32)> = s
                .get(3)
                .and_then(Value::as_array)
                .into_iter()
                .flatten()
                .filter_map(end)
                .collect();
            let looked = int(s.get(2)).min(u32::MAX.into()) as u32;
            ways.insert(
                ((x, y, z), keys),
                (ways.len() as u64 + 1, Search::again(&graph, &ends, looked)),
            );
        }
        nav.ready.insert(
            (m, can),
            Ready {
                graph,
                asked: ways.len() as u64,
                ways,
                made: int(o.get("made")).min(nav.tick),
                old,
            },
        );
    }
}
