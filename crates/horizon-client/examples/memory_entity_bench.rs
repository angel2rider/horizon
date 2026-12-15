//! Deterministic in-process retained-memory bench for a level's tracked
//! entities (`lan::entity::Entities`/`Tracker`, `ChunkMap.entityMap` and
//! `TrackedEntity.seenBy` from the game's side).
//!
//! ```text
//! cargo run --profile fast -p horizon-client-lib --example memory_entity_bench -- --json
//! cargo run --profile fast -p horizon-client-lib --example memory_entity_bench -- --json --small
//! ```
//!
//! A counting `GlobalAlloc` records live bytes. For each entity count the
//! fixture scene is built, four `Entities::tick` passes run (pairing, then
//! moving ticks with minecart steps, a stepped living bounce and a riding
//! passenger), the per-tick `EntityState` list is dropped, and the live
//! delta over the pre-scene baseline is the retained heap of the level's
//! `Entities` plus the viewer's `Tracker` for that many entities. Every
//! wire packet byte is folded into a SHA-256; the suite runs twice
//! in-process and exits non-zero if any count's hash differs between
//! passes. Base and branch runs must print identical hashes (retained
//! bytes are the metric under test and may differ). Fixed seed, no game
//! data. Sizes are `size_of` for the public types; the private
//! per-entity record's size is pinned by a unit test in `lan::entity`.

use horizon_client_lib as horizon_client;

use horizon_client::{
    fast_hash::FxHashSet,
    lan::{
        Body,
        entity::{Entities, EntityState, Riding, Tracked, Tracker, Viewer},
    },
};
use horizon_protocol::packets::play::MinecartStep;
use serde_json::json;
use sha2::{Digest, Sha256};
use std::{
    alloc::{GlobalAlloc, Layout, System},
    hint::black_box,
    sync::atomic::{AtomicUsize, Ordering},
    time::Instant,
};

// --- counting allocator (same pattern as memory_region_bench) ----------------

static LIVE_BYTES: AtomicUsize = AtomicUsize::new(0);

struct Counting;

unsafe impl GlobalAlloc for Counting {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        let ptr = unsafe { System.alloc(layout) };
        if !ptr.is_null() && layout.size() > 0 {
            LIVE_BYTES.fetch_add(layout.size(), Ordering::Relaxed);
        }
        ptr
    }
    unsafe fn dealloc(&self, ptr: *mut u8, layout: Layout) {
        if layout.size() > 0 {
            LIVE_BYTES.fetch_sub(layout.size(), Ordering::Relaxed);
        }
        unsafe { System.dealloc(ptr, layout) }
    }
    unsafe fn alloc_zeroed(&self, layout: Layout) -> *mut u8 {
        let ptr = unsafe { System.alloc_zeroed(layout) };
        if !ptr.is_null() && layout.size() > 0 {
            LIVE_BYTES.fetch_add(layout.size(), Ordering::Relaxed);
        }
        ptr
    }
    unsafe fn realloc(&self, ptr: *mut u8, layout: Layout, new_size: usize) -> *mut u8 {
        let ptr = unsafe { System.realloc(ptr, layout, new_size) };
        if !ptr.is_null() {
            if new_size >= layout.size() {
                LIVE_BYTES.fetch_add(new_size - layout.size(), Ordering::Relaxed);
            } else {
                LIVE_BYTES.fetch_sub(layout.size() - new_size, Ordering::Relaxed);
            }
        }
        ptr
    }
}

#[global_allocator]
static GLOBAL: Counting = Counting;

fn live() -> usize {
    LIVE_BYTES.load(Ordering::Relaxed)
}

// --- fixture ------------------------------------------------------------------

const SEED: u64 = 0x4d45_4d45_4e54; // "MEMEMENT"
const VIEWER_ID: i32 = 1;
const VIEW_DISTANCE: i32 = 12;

// Few kinds, repeated: per-entity kind storage is shared or duplicated
// exactly as the production code chooses, and the retained delta sees it.
const KINDS: &[&str] = &[
    "minecraft:item",
    "minecraft:zombie",
    "minecraft:pig",
    "minecraft:arrow",
    "minecraft:minecart",
    "minecraft:oak_boat",
    "minecraft:tnt",
    "minecraft:falling_block",
    "minecraft:item_frame",
    "minecraft:villager",
];

fn mix(mut x: u64) -> u64 {
    x ^= x >> 30;
    x = x.wrapping_mul(0xbf58_476d_1ce4_e5b9);
    x ^= x >> 27;
    x = x.wrapping_mul(0x94d0_49bb_1331_11eb);
    x ^= x >> 31;
    x
}

fn uuid_for(j: usize) -> u128 {
    let hi = mix(SEED ^ (j as u64).wrapping_mul(0x9e37_79b9_7f4a_7c15));
    let lo = mix(SEED ^ (j as u64).wrapping_mul(0xc2b2_ae3d_27d4_eb4f) ^ 0x5a5a_0002);
    ((hi as u128) << 64) | lo as u128
}

fn kind_id(kind: &str) -> Option<i32> {
    KINDS.iter().position(|k| *k == kind).map(|p| 100 + p as i32)
}

fn step(position: [f64; 3]) -> MinecartStep {
    MinecartStep {
        position,
        movement: [0.5, 0.0, 0.0],
        yaw: 0,
        pitch: 0,
        weight: 1.0,
    }
}

struct Scene {
    level: Entities,
    tracker: Tracker,
    out: Vec<Body>,
    chunks: FxHashSet<(i32, i32)>,
    riding: Riding,
}

fn build_states(count: usize) -> Vec<EntityState> {
    let mut states = Vec::with_capacity(count + 1);
    states.push(EntityState {
        id: VIEWER_ID,
        uuid: uuid_for(0),
        kind: "minecraft:player".into(),
        position: [0.0, 64.0, 0.0],
        stepped: true,
        ..EntityState::default()
    });
    for j in 0..count {
        let kind = KINDS[j % KINDS.len()];
        // A deterministic grid around the viewer origin, 2 blocks apart:
        // every entity gets a retained record in `Entities`; those in
        // tracking range also pair into the viewer's `Tracker`.
        let gx = (j % 224) as i32 - 112;
        let gz = (j / 224) as i32 - 112;
        let position = [f64::from(gx * 2), 64.0, f64::from(gz * 2)];
        let living = matches!(kind, "minecraft:zombie" | "minecraft:pig" | "minecraft:villager");
        states.push(EntityState {
            id: VIEWER_ID + 1 + j as i32,
            uuid: uuid_for(j + 1),
            kind: kind.into(),
            position,
            yaw: (j % 72) as f32 * 5.0,
            stepped: living,
            minecart_steps: (kind == "minecraft:minecart")
                .then(|| vec![step(position), step([position[0] + 0.5, position[1], position[2]])]),
            ..EntityState::default()
        });
    }
    states
}

fn build_riding(count: usize) -> Riding {
    // Every 25th entity (a boat or minecart in the kind cycle) carries the
    // next entity as a passenger, so the retained passenger list exists.
    let mut riding = Riding::default();
    for j in (0..count).step_by(25) {
        if j + 1 < count {
            riding.add(VIEWER_ID + 1 + j as i32, VIEWER_ID + 2 + j as i32);
        }
    }
    riding
}

impl Scene {
    fn tick(&mut self, states: &[EntityState], hasher: &mut Sha256, packets: &mut u64) {
        self.out.clear();
        let refs: Vec<&EntityState> = states.iter().collect();
        let mut viewers = [Viewer {
            entity_id: VIEWER_ID,
            spectator: false,
            permission: 0,
            horizon: true,
            moved: true,
            position: [0.0, 64.0, 0.0],
            view_distance: VIEW_DISTANCE,
            chunks: &self.chunks,
            sources: None,
            tracker: &mut self.tracker,
            out: &mut self.out,
            gone: None,
        }];
        self.level.tick(&refs, &self.riding, &mut viewers, |kind| {
            if kind == "minecraft:player" {
                Some(1)
            } else {
                kind_id(kind)
            }
        });
        for body in &self.out {
            for packet in body.packets() {
                hasher.update((packet.len() as u64).to_le_bytes());
                hasher.update(packet);
                *packets += 1;
            }
        }
        drop(self.tracker.take_events());
        black_box(&self.out[..]);
    }
}

fn run_count(count: usize) -> serde_json::Value {
    let started = Instant::now();
    let baseline = live();
    let mut scene = Scene {
        level: Entities::default(),
        tracker: Tracker::default(),
        out: Vec::new(),
        chunks: (-16..=16)
            .flat_map(|x| (-16..=16).map(move |z| (x, z)))
            .collect(),
        riding: build_riding(count),
    };
    let mut states = build_states(count);
    let mut hasher = Sha256::new();
    let mut packets = 0u64;
    // Pairing tick, then three moving ticks; living entities bounce
    // (`sync_position`) on the last so stepped paths are produced.
    scene.tick(&states, &mut hasher, &mut packets);
    for t in 0..3 {
        for (j, state) in states.iter_mut().enumerate().skip(1) {
            state.position[0] += 0.25;
            if t == 2 && state.stepped && j % 3 == 0 {
                state.sync_position = true;
            }
        }
        scene.tick(&states, &mut hasher, &mut packets);
        for state in states.iter_mut().skip(1) {
            state.sync_position = false;
        }
    }
    // The per-tick state list is the game's, rebuilt next tick: drop it so
    // only what `Entities`/`Tracker` retain is measured.
    drop(states);
    let retained = live().saturating_sub(baseline);
    let hash = format!("{:x}", hasher.finalize());
    drop(scene);
    let after_drop = live().saturating_sub(baseline);
    json!({
        "entities": count,
        "retained_bytes": retained,
        "retained_per_entity": retained as f64 / count as f64,
        "packets": packets,
        "sha256": hash,
        "live_after_drop_bytes": after_drop,
        "elapsed_ms": started.elapsed().as_secs_f64() * 1e3,
    })
}

const USAGE: &str = "usage: memory_entity_bench [--json] [--small] [--entities N[,N...]]\n\
                     defaults: entities 1000,10000,50000; --small: 1000";

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let mut as_json = false;
    let mut counts: Option<Vec<usize>> = None;
    let mut args = std::env::args().skip(1);
    while let Some(arg) = args.next() {
        match arg.as_str() {
            "--help" | "-h" => {
                println!("{USAGE}");
                return Ok(());
            }
            "--json" => as_json = true,
            "--small" => counts = Some(vec![1000]),
            "--entities" => {
                let text = args.next().ok_or("--entities requires a count")?;
                counts = Some(parse_counts(&text)?);
            }
            _ if let Some(v) = arg.strip_prefix("--entities=") => {
                counts = Some(parse_counts(v)?);
            }
            _ => return Err(format!("unknown argument {arg}\n{USAGE}").into()),
        }
    }
    let counts = counts.unwrap_or_else(|| vec![1000, 10000, 50000]);
    let sizes = json!({
        "EntityState": std::mem::size_of::<EntityState>(),
        "Tracked": std::mem::size_of::<Tracked>(),
        "Tracker": std::mem::size_of::<Tracker>(),
        "Entities": std::mem::size_of::<Entities>(),
    });
    // Two in-process passes: identical hashes or the fixture is not
    // deterministic and nothing it prints can be trusted.
    let mut passes = Vec::new();
    for _ in 0..2 {
        passes.push(counts.iter().map(|&n| run_count(n)).collect::<Vec<_>>());
    }
    for (a, b) in passes[0].iter().zip(&passes[1]) {
        if a["sha256"] != b["sha256"] || a["packets"] != b["packets"] {
            return Err(format!("nondeterministic pass:\n{a}\n{b}").into());
        }
    }
    let report = json!({
        "counts": counts,
        "sizes": sizes,
        "passes": passes,
    });
    if as_json {
        println!("{report}");
    } else {
        for row in &passes[0] {
            println!(
                "entities={} retained_bytes={} retained_per_entity={:.1} packets={} sha256={}",
                row["entities"], row["retained_bytes"], row["retained_per_entity"], row["packets"],
                row["sha256"]
            );
        }
    }
    Ok(())
}

fn parse_counts(text: &str) -> Result<Vec<usize>, Box<dyn std::error::Error>> {
    let mut out = Vec::new();
    for part in text.split(',') {
        let n: usize = part.parse()?;
        if n == 0 {
            return Err(format!("--entities must be positive, got {text}").into());
        }
        out.push(n);
    }
    Ok(out)
}

