//! Machines from a carried mod's own processing recipes: a Java mod's crusher,
//! alloy smelter or generator registers a recipe type and reads its recipes from
//! JSON. The port pack writes them as Horizon machine declarations
//! (`data/<id>/horizon/machine/`), which a block entity no native mod claims
//! ticks from (`docs/modpacks.md`).

use horizon_mod_package::content::{Machine, MachineOutput, MachineRecipe, namespaced_id};
use serde_json::Value;
use std::collections::BTreeMap;

/// The keys a processing recipe names its inputs with, in the order tried.
const INPUTS: [&str; 5] = ["ingredients", "inputs", "input", "ingredient", "items"];
/// The keys it names its outputs with.
const OUTPUTS: [&str; 4] = ["result", "output", "results", "outputs"];
/// The keys it names its work time with, in ticks.
const TIMES: [&str; 5] = [
    "processing_time",
    "cooking_time",
    "duration",
    "time",
    "ticks",
];
/// The keys it names its energy cost with, in FE.
const ENERGIES: [&str; 5] = ["energy", "energy_cost", "energy_required", "power", "fe"];

/// One machine recipe from a recipe file, if it is a plain processing recipe:
/// inputs 26.3 can match, outputs, and a positive time. `kind` is its recipe type.
pub fn recipe(kind: &str, v: &Value) -> Option<MachineRecipe> {
    if kind.starts_with("minecraft:") {
        return None;
    }
    let inputs = inputs(INPUTS.iter().find_map(|k| v.get(*k))?)?;
    if !inputs.iter().all(input) {
        return None;
    }
    let outputs = outputs(OUTPUTS.iter().find_map(|k| v.get(*k))?);
    if inputs.is_empty() || outputs.is_empty() {
        return None;
    }
    let time = number(&TIMES, v).filter(|t| *t > 0)?;
    Some(MachineRecipe {
        inputs,
        outputs,
        time,
        energy: number(&ENERGIES, v).unwrap_or(0),
    })
}

/// Every machine of a carried mod's recipe files, by recipe type id, in the
/// order of `files`. Only `id`'s own recipe types become machines: a recipe for
/// another mod's machine is that mod's carry's.
pub fn machines<'a>(
    files: impl IntoIterator<Item = (&'a str, &'a Value)>,
    id: &str,
) -> BTreeMap<String, Machine> {
    let mut out: BTreeMap<String, Machine> = BTreeMap::new();
    for (_, v) in files {
        let Some(kind) = v["type"].as_str() else {
            continue;
        };
        if kind.split_once(':').map(|(ns, _)| ns) != Some(id) {
            continue;
        }
        let Some(recipe) = recipe(kind, v) else {
            continue;
        };
        out.entry(kind.to_owned())
            .or_insert_with(|| Machine {
                id: kind.to_owned(),
                recipes: Vec::new(),
            })
            .recipes
            .push(recipe);
    }
    out
}

/// One field's inputs: each entry of a list is a slot (1.21.1's `ingredients`),
/// converted to 26.3's form ([crate::carry::ingredient]); a single value is one
/// slot. None when a slot has no 26.3 form (a custom ingredient type).
fn inputs(v: &Value) -> Option<Vec<Value>> {
    let slots: Vec<&Value> = match v {
        Value::Array(list) => list.iter().collect(),
        one => vec![one],
    };
    slots.into_iter().map(crate::carry::ingredient).collect()
}

/// Whether an input is a form the game can match: an item id, a `#tag` or a
/// list of item ids.
fn input(v: &Value) -> bool {
    match v {
        Value::String(s) => namespaced_id(s.strip_prefix('#').unwrap_or(s)),
        Value::Array(list) => {
            !list.is_empty()
                && list.iter().all(|v| {
                    v.as_str()
                        .is_some_and(|s| !s.starts_with('#') && namespaced_id(s))
                })
        }
        _ => false,
    }
}

/// One field's outputs: each entry of a list is an output, a single value one.
fn outputs(v: &Value) -> Vec<MachineOutput> {
    let entries: Vec<&Value> = match v {
        Value::Array(list) => list.iter().collect(),
        one => vec![one],
    };
    entries.into_iter().filter_map(output).collect()
}

/// One output: a bare item id, or an object with `id` (26.3) or `item` (1.21.1),
/// a `count` and maybe a `chance`.
fn output(v: &Value) -> Option<MachineOutput> {
    match v {
        Value::String(id) if namespaced_id(id) => Some(MachineOutput {
            id: id.clone(),
            count: 1,
            chance: None,
        }),
        Value::Object(o) => {
            let id = o.get("id").or_else(|| o.get("item"))?.as_str()?;
            if !namespaced_id(id) {
                return None;
            }
            let count = o
                .get("count")
                .and_then(Value::as_u64)
                .unwrap_or(1)
                .clamp(1, 99) as u32;
            let chance = o
                .get("chance")
                .and_then(Value::as_f64)
                .map(|c| c as f32)
                .filter(|c| c.is_finite() && (0.0..=1.0).contains(c));
            Some(MachineOutput {
                id: id.to_owned(),
                count,
                chance,
            })
        }
        _ => None,
    }
}

/// The first of `keys` in `v` as a whole number, clamped to `u32`.
fn number(keys: &[&str], v: &Value) -> Option<u32> {
    keys.iter().find_map(|k| {
        let n = v.get(*k)?.as_f64()?;
        Some(n.max(0.0).round().min(f64::from(u32::MAX)) as u32)
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn reads_inputs_outputs_time_and_energy() {
        let v = json!({
            "type": "gem:crushing",
            "ingredients": [{"item": "minecraft:iron_ore"}, {"tag": "c:raw_materials"}],
            "result": {"id": "gem:dust", "count": 2},
            "processing_time": 100,
            "energy": 40
        });
        assert_eq!(
            recipe("gem:crushing", &v),
            Some(MachineRecipe {
                inputs: vec![json!("minecraft:iron_ore"), json!("#c:raw_materials")],
                outputs: vec![MachineOutput {
                    id: "gem:dust".into(),
                    count: 2,
                    chance: None,
                }],
                time: 100,
                energy: 40,
            })
        );
    }

    #[test]
    fn chance_outputs_and_output_lists() {
        let v = json!({
            "type": "gem:sifting",
            "input": "minecraft:gravel",
            "outputs": [
                {"item": "minecraft:flint", "chance": 0.25},
                "minecraft:sand"
            ],
            "time": 20
        });
        assert_eq!(
            recipe("gem:sifting", &v).unwrap().outputs,
            [
                MachineOutput {
                    id: "minecraft:flint".into(),
                    count: 1,
                    chance: Some(0.25),
                },
                MachineOutput {
                    id: "minecraft:sand".into(),
                    count: 1,
                    chance: None,
                },
            ]
        );
    }

    #[test]
    fn vanilla_types_and_recipes_without_a_time_are_not_machines() {
        let smelting = json!({
            "type": "minecraft:smelting",
            "ingredient": "minecraft:iron_ore",
            "result": "minecraft:iron_ingot",
            "cooking_time": 200
        });
        assert_eq!(recipe("minecraft:smelting", &smelting), None);
        let crafting = json!({
            "type": "gem:crafting",
            "ingredients": ["gem:gem"],
            "result": "gem:block"
        });
        assert_eq!(recipe("gem:crafting", &crafting), None);
    }

    #[test]
    fn a_custom_ingredient_leaves_the_recipe_alone() {
        let v = json!({
            "type": "gem:infuse",
            "ingredients": [{"type": "gem:ore", "tag": "c:ores"}],
            "result": "gem:gem",
            "time": 60
        });
        assert_eq!(recipe("gem:infuse", &v), None);
    }

    #[test]
    fn machines_group_by_the_mods_own_recipe_types() {
        let a = json!({
            "type": "gem:crushing",
            "ingredients": ["minecraft:iron_ore"],
            "result": "gem:iron_dust",
            "time": 100
        });
        let b = json!({
            "type": "gem:crushing",
            "ingredients": ["minecraft:gold_ore"],
            "result": "gem:gold_dust",
            "time": 100
        });
        let other = json!({
            "type": "other:crushing",
            "ingredients": ["minecraft:copper_ore"],
            "result": "other:copper_dust",
            "time": 100
        });
        let found = machines(
            [
                ("data/gem/recipe/iron.json", &a),
                ("data/gem/recipe/gold.json", &b),
                ("data/gem/recipe/copper.json", &other),
            ],
            "gem",
        );
        assert_eq!(found.len(), 1);
        let machine = &found["gem:crushing"];
        assert_eq!(machine.id, "gem:crushing");
        assert_eq!(machine.recipes.len(), 2);
        assert_eq!(machine.recipes[0].outputs[0].id, "gem:iron_dust");
        assert_eq!(machine.recipes[1].outputs[0].id, "gem:gold_dust");
    }
}
