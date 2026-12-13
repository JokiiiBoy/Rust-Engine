//! A headless raid that runs the extraction-shooter systems together and
//! prints what happens: a player spawns with a loadout, searches a crate,
//! crosses a radiation field and a trap anomaly, finds an artifact with a
//! detector, chops wood and builds a shelter to sit out a surge, fights off
//! a mutant pack with simulated bullets, and runs for the extract.
//!
//! `cargo run --release --example raid` (add a seed: `-- 7`).
//!
//! Nothing here draws; it's the game logic a real client or server would
//! run every tick, with the rendering left out.

use rust_engine::ai::{Brain, Noise, Stimulus, Temperament};
use rust_engine::ballistics::{Ammo, Armor, Ballistics, Bullet, Hitbox, ImpactKind, Scene, SurfaceMaterial};
use rust_engine::building::{Base, BuildRules, PieceKind, Placement, Tier};
use rust_engine::collision::{Brush, CollisionWorld};
use rust_engine::gather::{ResourceField, ResourceNode};
use rust_engine::glam::{IVec3, Vec2, Vec3};
use rust_engine::hazard::{self, Area, Detector, Hazard, HazardEvent, HazardField, Surge, SurgePhase, Trap};
use rust_engine::health::{humanoid_zone, Bleed, Body, ChannelRule};
use rust_engine::inventory::{Grid, ItemDef, ItemDefs, Loadout};
use rust_engine::loot::{LootTable, LootTables};
use rust_engine::nav::{NavGrid, PathFollower};
use rust_engine::raid::{settle, Extract, ExtractRule, LootBox, Raid, RaidEvent};
use rust_engine::rng::Rng;
use rust_engine::save;

const RADIATION: usize = 0;
const BURN: usize = 1;
const AMMO: u32 = 1;
const AXE: u32 = 2;
const PLAYER: u64 = 1;
const DT: f32 = 0.05;

fn ground(x: f32, z: f32) -> f32 {
    (x * 0.05).sin() * 0.6 + (z * 0.07).cos() * 0.4
}

fn main() {
    let seed: u64 = std::env::args().nth(1).and_then(|s| s.parse().ok()).unwrap_or(1);
    let mut rng = Rng::new(seed);
    let log = |t: f32, s: String| println!("[{:>5.1}s] {s}", t);

    // ---- Items, loot, loadout ----
    let mut items = ItemDefs::new();
    let rounds = items.add(ItemDef::new("5.45 rounds", 1, 1).stack(60).weight(0.01).value(3).tags(AMMO));
    let rifle = items.add(ItemDef::new("rifle", 4, 2).weight(3.4).value(900).durability(100.0));
    let bandage = items.add(ItemDef::new("bandage", 1, 1).stack(4).value(40));
    let canned = items.add(ItemDef::new("canned meat", 1, 1).value(30));
    let wood = items.add(ItemDef::new("wood", 1, 1).stack(500).weight(0.1).value(1));
    let artifact = items.add(ItemDef::new("glowing stone", 1, 1).weight(0.5).value(5000));
    let rig = items.add(ItemDef::new("chest rig", 2, 2).weight(1.0).container(4, 2));
    let pack = items.add(ItemDef::new("backpack", 4, 5).weight(1.5).container(5, 5));
    let case = items.add(ItemDef::new("secure case", 2, 2).container(2, 2));
    let hatchet = items.add(ItemDef::new("hatchet", 1, 3).weight(0.9).tags(AXE));

    let mut tables = LootTables::new();
    let meds = tables.add(LootTable::new("meds", 1, 2).item(3.0, bandage, 1, 3).nothing(1.0));
    let food = tables.add(LootTable::new("food", 1, 1).item(1.0, canned, 1, 1));
    let crate_table = tables.add(LootTable::new("crate", 3, 5).table(2.0, meds).table(2.0, food).item(1.0, rounds, 20, 60).worn(0.3, rifle, 0.2, 0.7));

    let mut kit = Loadout::new().with_slot("primary", 0, false).with_slot("rig", 0, false).with_slot("backpack", 0, false).with_slot("melee", 0, false).with_slot("secure", 0, true);
    kit.equip(&items, 0, items.make(rifle, 1)).unwrap();
    kit.equip(&items, 1, items.make(rig, 1)).unwrap();
    kit.equip(&items, 2, items.make(pack, 1)).unwrap();
    kit.equip(&items, 3, items.make(hatchet, 1)).unwrap();
    kit.equip(&items, 4, items.make(case, 1)).unwrap();
    kit.insert(&items, items.make(rounds, 60)).unwrap();
    kit.insert(&items, items.make(rounds, 60)).unwrap();
    kit.insert(&items, items.make(bandage, 2)).unwrap();

    // ---- The map ----
    let mut brushes = vec![
        // A ruined farmhouse and a concrete bunker.
        Brush::cuboid(Vec3::new(30.0, -1.0, 10.0), Vec3::new(30.3, 3.0, 20.0)),
        Brush::cuboid(Vec3::new(30.0, -1.0, 20.0), Vec3::new(40.0, 3.0, 20.3)),
        Brush::cuboid(Vec3::new(60.0, -1.0, -20.0), Vec3::new(70.0, 4.0, -10.0)),
    ];
    let materials = [0u16, 0, 1];
    let mut field = HazardField::new();
    field.add(Hazard::new(0, Vec3::new(50.0, 0.0, 30.0), Area::Sphere { radius: 14.0 }, RADIATION, 6.0));
    field.add(Hazard::new(1, Vec3::new(20.0, 0.0, 40.0), Area::Sphere { radius: 2.5 }, BURN, 0.0).trap(Trap::new(2.0, 3.5, 45.0, BURN).timing(0.8, 5.0).impulse(4.0)));
    field.add(Hazard::new(2, Vec3::new(80.0, 0.0, 45.0), Area::Sphere { radius: 6.0 }, BURN, 2.0).pull(6.0).drifting(3.0, 0.2, 0.0));
    let mut artifact_spot = field.hazards[2].random_point(&mut rng);
    artifact_spot.y = ground(artifact_spot.x, artifact_spot.z);
    // Surges come every 10-15 minutes; this run sets one off once the shack is up.
    let mut surge = Surge::new(seed, (600.0, 900.0), 20.0, 25.0, RADIATION, 30.0);
    let mut surges_survived = 0;
    let mut nodes = ResourceField::default();
    nodes.add(ResourceNode::new(0, Vec3::new(95.0, 0.0, 15.0), wood, 300, 25).tool(AXE).respawn(900.0));
    let mut crate_grid = Grid::new(6, 4);
    tables.fill(&items, crate_table, &mut rng, &mut crate_grid);
    let mut crate_box = LootBox::new(Vec3::new(35.0, 0.0, 15.0), crate_grid, 0.8);

    let mut raid = Raid::new(
        seed,
        30.0 * 60.0,
        vec![
            Extract::new("Rail bridge", Vec3::new(140.0, 0.0, 0.0), 6.0, 7.0, ExtractRule::Always),
            Extract::new("Smugglers' boat", Vec3::new(0.0, 0.0, 120.0), 6.0, 7.0, ExtractRule::Pay(vec![(rounds, 200)])),
        ],
        vec![Vec3::new(5.0, 0.0, 5.0)],
    );
    let spawn = raid.join(PLAYER);
    let mut pos = Vec3::new(spawn.x, ground(spawn.x, spawn.z), spawn.z);
    let mut body = Body::humanoid().with_rule(RADIATION, ChannelRule::Dose { threshold: 40.0, rate: 0.12, decay: 0.05 }).with_need("food", 100.0, 0.02, 1.0);
    let mut vest = Armor::new(4, 60.0, 1 << 1 | 1 << 2);
    log(raid.time, format!("Spawned at {:.0},{:.0} carrying {:.1} kg worth {}", pos.x, pos.z, kit.weight(&items), kit.value(&items)));

    // ---- Navigation ----
    let mut nav = NavGrid::from_height(Vec2::new(-20.0, -40.0), 1.0, 200, 200, ground, 35.0);
    nav.block_brushes(&CollisionWorld::new(brushes.clone()), 0.35, 1.8, 0.4);
    // AI keeps away from the anomalies.
    for h in &field.hazards {
        let r = h.area.depth() + 2.0;
        nav.set_area(Vec2::new(h.position.x - r, h.position.z - r), Vec2::new(h.position.x + r, h.position.z + r), 8);
    }

    // ---- The plan ----
    enum Goal {
        Walk(Vec3),
        Search,
        Detect,
        Chop,
        Build,
        Shelter,
        Extract,
    }
    let plan = vec![
        Goal::Walk(Vec3::new(35.0, 0.0, 14.0)),
        Goal::Search,
        Goal::Walk(Vec3::new(48.0, 0.0, 28.0)),
        Goal::Walk(Vec3::new(21.0, 0.0, 41.0)),
        Goal::Walk(Vec3::new(72.0, 0.0, 40.0)),
        Goal::Detect,
        Goal::Walk(Vec3::new(93.0, 0.0, 15.0)),
        Goal::Chop,
        Goal::Walk(Vec3::new(100.0, 0.0, 0.0)),
        Goal::Build,
        Goal::Shelter,
        Goal::Extract,
    ];
    let mut step = 0;
    let mut path: Option<PathFollower> = None;
    let mut timer = 0.0f32;
    let mut base: Option<Base> = None;
    let rules = BuildRules { tiers: vec![Tier { name: "wood".into(), hp: 250.0, cost: vec![(wood, 20)], decay: 5.0 }], ..Default::default() };

    // ---- Mutants ----
    let mut pack_brains: Vec<(Brain, Vec3, Body, Option<PathFollower>)> = (0..3)
        .map(|i| {
            let home = Vec3::new(110.0 + i as f32 * 3.0, 0.0, -8.0 + i as f32 * 2.0);
            let mut b = Brain::new(home, Temperament { run_speed: 7.5, attack_range: 1.6, ..Default::default() }, seed + i);
            b.pack = Some(1);
            (b, home, Body::single(160.0), None)
        })
        .collect();
    let bal = Ballistics { materials: vec![SurfaceMaterial { resistance: 200.0, ricochet: 0.3 }, SurfaceMaterial { resistance: 900.0, ricochet: 0.6 }], ..Default::default() };
    let ammo = Ammo::new(880.0, 48.0, 35.0);
    let mut bullets: Vec<Bullet> = Vec::new();
    let mut shot_cooldown = 0.0f32;
    let mut bite_cooldown = [0.0f32; 3];
    let mut prev_state = [rust_engine::ai::BrainState::Idle; 3];
    let mut shots_fired = 0;
    let detector = Detector::new(25.0);

    'raid: loop {
        let t = raid.time;
        // Hazards and surge.
        let mut exposure = field.sample(pos);
        let sheltered = base.as_ref().is_some_and(|_| hazard::sheltered(&CollisionWorld::new(brushes.clone()), pos + Vec3::Y));
        let phase_change = surge.update(DT);
        exposure.add(&surge.exposure(sheltered));
        body.expose(&exposure, DT);
        pos += field.force(pos) * DT * 0.3;
        let mut bodies = vec![(PLAYER, pos)];
        bodies.extend(pack_brains.iter().enumerate().filter(|(_, m)| !m.2.dead).map(|(i, m)| (10 + i as u64, m.1)));
        for ev in field.update(DT, &bodies) {
            match ev {
                HazardEvent::Charging { .. } => log(t, "The air crackles: an anomaly is charging".into()),
                HazardEvent::Discharge { hits, channel, .. } => {
                    for (id, dmg, push) in hits {
                        if id == PLAYER {
                            body.expose(&hazard::Exposure::single(channel, dmg), 1.0);
                            pos += push * 0.3;
                            log(t, format!("Burned by the anomaly for {dmg:.0} (hp {:.0})", body.hp()));
                        }
                    }
                }
            }
        }
        if let Some(p) = phase_change {
            match p {
                SurgePhase::Warning => log(t, "Sirens: a surge is coming. Get under cover!".into()),
                SurgePhase::Active => log(t, format!("The surge hits ({})", if sheltered { "sheltered" } else { "out in the open" })),
                SurgePhase::Calm => {
                    surges_survived += 1;
                    log(t, "The surge passes".into());
                }
            }
        }
        if body.tick(DT) {
            log(t, "Died".into());
            raid.kill(PLAYER, None);
        }

        // The plan.
        let mut moving = None;
        match plan.get(step) {
            Some(Goal::Walk(to)) => {
                if path.is_none() {
                    path = nav.find_path(pos, *to).map(PathFollower::new).or_else(|| Some(PathFollower::new(vec![pos, *to])));
                }
                match path.as_mut().and_then(|f| f.steer(pos)) {
                    Some(d) => moving = Some(d),
                    None => {
                        path = None;
                        step += 1;
                    }
                }
            }
            Some(Goal::Search) => {
                let seen = crate_box.search(PLAYER, DT);
                if seen == crate_box.grid.items.len() {
                    let mut taken = 0;
                    while let Some(p) = crate_box.grid.items.pop() {
                        if kit.insert(&items, p.item.clone()).is_ok() {
                            taken += 1;
                        } else {
                            crate_box.grid.items.push(p);
                            break;
                        }
                    }
                    log(t, format!("Searched the crate: took {taken} items, now {:.1} kg", kit.weight(&items)));
                    step += 1;
                }
            }
            Some(Goal::Detect) => {
                let r = detector.read_points(&[artifact_spot], pos);
                if r.distance < 1.0 {
                    kit.slots[4].item.as_mut().unwrap().contents.as_mut().unwrap().insert(&items, items.make(artifact, 1)).unwrap();
                    log(t, "Dug up a glowing stone and stashed it in the secure case".into());
                    step += 1;
                } else {
                    moving = Some(r.direction);
                    timer -= DT;
                    if timer <= 0.0 {
                        timer = 1.0;
                        log(t, format!("Detector: {:.1} m, beeping every {:.2}s", r.distance, r.beep_interval));
                    }
                }
            }
            Some(Goal::Chop) => {
                timer -= DT;
                if timer <= 0.0 {
                    timer = 0.8;
                    match nodes.nearest(pos, 4.0).and_then(|i| nodes.nodes[i].hit(AXE, 1.0, &mut rng)) {
                        Some(got) => {
                            for (k, n) in got {
                                kit.insert(&items, items.make(k, n)).ok();
                            }
                            if kit.count(wood) >= 120 {
                                log(t, format!("Chopped {} wood", kit.count(wood)));
                                step += 1;
                            }
                        }
                        None => step += 1,
                    }
                }
            }
            Some(Goal::Build) => {
                let origin = Vec3::new(pos.x - 1.5, ground(pos.x, pos.z) + 0.3, pos.z - 1.5);
                let mut b = Base::new(PLAYER, origin, 0.0);
                let g = |p: Vec3| ground(p.x, p.z);
                let at = |kind, x, y, z, edge| Placement { kind, cell: IVec3::new(x, y, z), edge };
                use rust_engine::building::Edge::*;
                let parts = [
                    at(PieceKind::Foundation, 0, 0, 0, None),
                    at(PieceKind::Wall, 0, 0, 0, Some(North)),
                    at(PieceKind::Wall, 0, 0, 0, Some(East)),
                    at(PieceKind::Wall, -1, 0, 0, Some(East)),
                    at(PieceKind::Doorway, 0, 0, -1, Some(North)),
                    at(PieceKind::Roof, 0, 1, 0, None),
                ];
                for p in parts {
                    if let Err(e) = b.place(&rules, p, 0, PLAYER, &g, &mut kit) {
                        log(t, format!("Couldn't build {:?}: {e:?}", p.kind));
                    }
                }
                let door = b.iter().find(|(_, p)| p.kind == PieceKind::Doorway).map(|(i, _)| i).unwrap();
                b.hang_door(door);
                b.toggle_door(door, PLAYER);
                log(t, format!("Built a shack of {} pieces ({} wood left)", b.iter().count(), kit.count(wood)));
                brushes.extend(b.brushes(&rules).into_iter().map(|(_, br)| br));
                pos = Vec3::new(origin.x + 1.5, origin.y, origin.z + 1.5);
                base = Some(b);
                surge.trigger();
                step += 1;
            }
            Some(Goal::Shelter) => {
                if surges_survived > 0 {
                    step += 1;
                }
            }
            Some(Goal::Extract) => {
                if path.is_none() {
                    path = nav.find_path(pos, raid.extracts[0].position).map(PathFollower::new);
                }
                moving = path.as_mut().and_then(|f| f.steer(pos)).or(Some((raid.extracts[0].position - pos).with_y(0.0).normalize_or_zero()));
                if pos.distance(raid.extracts[0].position.with_y(pos.y)) < 3.0 {
                    moving = None;
                }
            }
            None => {}
        }
        if let Some(d) = moving {
            let speed = 4.0 * body.speed_factor() * if kit.weight(&items) > 25.0 { 0.8 } else { 1.0 };
            pos += d * speed * DT;
            pos.y = ground(pos.x, pos.z);
        }

        // Mutants: see, hear, think, move, bite.
        let world = CollisionWorld::new(brushes.clone());
        let los = |a: Vec3, b: Vec3| !world.trace_ray(a, b).hit();
        let player_seen = [Stimulus { id: PLAYER, position: pos + Vec3::Y * 1.2, visibility: if moving.is_some() { 1.0 } else { 0.6 } }];
        let mut noises = Vec::new();
        let mut alerts = Vec::new();
        for (i, (brain, mpos, mbody, follow)) in pack_brains.iter_mut().enumerate() {
            if mbody.dead {
                continue;
            }
            let fwd = (brain.memory.last_known - *mpos).with_y(0.0).normalize_or(Vec3::X);
            let was = brain.memory.alerted();
            brain.memory.perceive(&brain.senses, *mpos + Vec3::Y, fwd, &player_seen, &noises, &los, DT);
            if !was && brain.memory.alerted() {
                log(t, format!("Mutant {i} spots you and howls"));
                alerts.push(brain.memory.last_known);
            }
            let intent = brain.think(DT, *mpos, mbody.fraction());
            if intent.state == rust_engine::ai::BrainState::Flee && brain.state != prev_state[i] {
                log(t, format!("Mutant {i} is badly hurt and runs"));
            }
            prev_state[i] = brain.state;
            if intent.new_goal {
                *follow = intent.move_to.and_then(|g| nav.find_path(*mpos, g)).map(PathFollower::new);
            }
            if let Some(d) = follow.as_mut().and_then(|f| f.steer(*mpos)) {
                *mpos += d * intent.speed * DT;
                mpos.y = ground(mpos.x, mpos.z);
            } else if let Some(g) = intent.move_to {
                *mpos += (g - *mpos).with_y(0.0).normalize_or_zero() * intent.speed * DT;
            }
            bite_cooldown[i] -= DT;
            if intent.attack == Some(PLAYER) && bite_cooldown[i] <= 0.0 && mpos.distance(pos) < 2.0 {
                bite_cooldown[i] = 1.2;
                let local = Vec3::new(rng.range(-0.3, 0.3), rng.range(0.3, 1.4), 0.0);
                let part = humanoid_zone(local, 1.8);
                let dmg = if vest.covers(part) { vest.hit(18.0, 8.0, 0.3, &mut rng).damage } else { 18.0 };
                body.damage(part, dmg);
                if rng.chance(0.3) {
                    body.wound(part, Bleed::Light);
                }
                log(t, format!("Bitten on the {} for {dmg:.0} (hp {:.0})", body.parts[part].name, body.hp()));
            }
        }
        // Pack calls.
        for at in alerts {
            for (b, ..) in pack_brains.iter_mut() {
                if !b.memory.alerted() {
                    b.alert(PLAYER, at);
                }
            }
        }

        // Shooting back.
        shot_cooldown -= DT;
        let target = pack_brains.iter().enumerate().filter(|(_, m)| !m.2.dead && m.1.distance(pos) < 25.0 && los(pos + Vec3::Y * 1.5, m.1 + Vec3::Y)).map(|(i, m)| (i, m.1)).min_by(|a, b| a.1.distance(pos).total_cmp(&b.1.distance(pos)));
        if let Some((_, mpos)) = target {
            if shot_cooldown <= 0.0 && kit.count(rounds) > 0 {
                shot_cooldown = 0.12;
                kit.remove(rounds, 1);
                shots_fired += 1;
                let eye = pos + Vec3::Y * 1.5;
                let aim = (mpos + Vec3::Y * 0.8 - eye).normalize();
                bullets.extend(Bullet::fire(&ammo, PLAYER, eye, aim, 0.01 * body.sway_factor(), &mut rng));
                noises.push(Noise { source: PLAYER, position: pos, radius: 150.0 });
            }
        }
        let hitboxes: Vec<Hitbox> = pack_brains.iter().enumerate().filter(|(_, m)| !m.2.dead).map(|(i, m)| Hitbox { id: 10 + i as u64, a: m.1 + Vec3::Y * 0.4, b: m.1 + Vec3::Y * 0.9, radius: 0.45 }).collect();
        let mut mats = materials.to_vec();
        mats.resize(brushes.len(), 0);
        let scene = Scene { world: &world, brush_materials: &mats, hitboxes: &hitboxes };
        for imp in bal.step(&mut bullets, DT, &scene, &mut rng) {
            if let ImpactKind::Target(id) = imp.kind {
                let (b, _, mb, _) = &mut pack_brains[(id - 10) as usize];
                if mb.damage(0, imp.damage).died {
                    log(t, format!("Mutant {} drops ({shots_fired} rounds fired so far)", id - 10));
                } else {
                    b.alert(PLAYER, pos);
                }
            }
        }

        // Treat bleeding when it's safe.
        if body.bleeding() != Bleed::None && kit.count(bandage) > 0 && target.is_none() {
            for i in 0..body.parts.len() {
                if body.parts[i].bleed != Bleed::None {
                    kit.remove(bandage, 1);
                    body.stop_bleed(i, true);
                    log(t, format!("Bandaged the {}", body.parts[i].name));
                }
            }
        }

        // The raid.
        for ev in raid.update(DT, &[(PLAYER, pos)], |_, x| raid_allows(x)) {
            match ev {
                RaidEvent::ExtractStarted { extract, .. } => log(t, format!("Extracting at {}...", raid.extracts[extract].name)),
                RaidEvent::ExtractCancelled { .. } => log(t, "Left the extract zone".into()),
                RaidEvent::Extracted { extract, .. } => {
                    log(t, format!("Extracted at {}", raid.extracts[extract].name));
                    break 'raid;
                }
                RaidEvent::TimeUp { .. } => {
                    log(t, "Time's up: missing in action".into());
                    break 'raid;
                }
                _ => {}
            }
        }
        if !raid.raider(PLAYER).unwrap().status.active() {
            break;
        }
    }

    // ---- After the raid ----
    let status = raid.raider(PLAYER).unwrap().status;
    let lost = settle(status, &mut kit);
    println!();
    println!("Outcome: {status:?}");
    println!("Health {:.0}/{:.0}, radiation dose {:.0}, food {:.0}%", body.hp(), body.max_hp(), body.dose.get(RADIATION), body.needs[0].value);
    for p in &body.parts {
        println!("  {:<10} {:>3.0}/{:<3.0}{}{}", p.name, p.hp, p.max, if p.bleed != Bleed::None { " bleeding" } else { "" }, if p.fractured { " fractured" } else { "" });
    }
    println!("Vest durability {:.0}/{:.0}", vest.durability, vest.max_durability);
    println!("Kept gear worth {} ({} items lost)", kit.value(&items), lost.len());
    let path = std::env::temp_dir().join("rust_engine_raid_stash.sav");
    save::save(&path, 1, &kit).expect("save");
    let (_, back): (u32, Loadout) = save::load(&path).expect("load");
    println!("Stash saved and reloaded: {} slots, {:.1} kg", back.slots.len(), back.weight(&items));
    if let Some(b) = &base {
        println!("Shack left standing: {} pieces, upkeep {:?} per day", b.iter().count(), b.upkeep(&rules));
    }
}

fn raid_allows(extract: usize) -> bool {
    // The paid boat isn't used in this run.
    extract == 0
}
