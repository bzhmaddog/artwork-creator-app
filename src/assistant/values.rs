//! The values a model gives: checked against a tool's schema, then read. Every refusal
//! says which field is wrong and what it takes, for the model to correct itself.

use serde_json::{Map, Value, json};

use crate::document::gradient::{Gradient, GradientKind, MAX_STOPS, Stop};
use crate::document::variables::{Kind, Variable};
use crate::render::effects::{
    EffectInstance, ParamKind, ParamSpec, color_from_hex, color_to_hex, registry,
};

/// What a color may be, as told to the model.
const COLOR: &str = "\"#rrggbb\", \"#rrggbbaa\", or \"$name\" to link it to that color variable";
/// Longest piece of what the model sent that an error quotes.
const QUOTED: usize = 60;

// ---- Schemas ----

pub fn number(min: f64, max: f64, description: &str) -> Value {
    json!({"type": "number", "minimum": min, "maximum": max, "description": description})
}

pub fn whole(min: u32, max: u32, description: &str) -> Value {
    json!({"type": "integer", "minimum": min, "maximum": max, "description": description})
}

pub fn text(max: usize, description: &str) -> Value {
    json!({"type": "string", "minLength": 1, "maxLength": max, "description": description})
}

pub fn flag(description: &str) -> Value {
    json!({"type": "boolean", "description": description})
}

pub fn choice<S: AsRef<str>>(options: &[S], description: &str) -> Value {
    let options: Vec<&str> = options.iter().map(AsRef::as_ref).collect();
    json!({"type": "string", "enum": options, "description": description})
}

/// An object with these fields and no other.
pub fn object(fields: Value, required: &[&str]) -> Value {
    json!({
        "type": "object",
        "properties": fields,
        "required": required,
        "additionalProperties": false,
    })
}

fn color_schema() -> Value {
    text(200, COLOR)
}

fn gradient_schema() -> Value {
    let stop = object(
        json!({
            "at": number(0.0, 1.0, "0 is the start, 1 the end"),
            "color": color_schema(),
        }),
        &["at", "color"],
    );
    let mut gradient = object(
        json!({
            "kind": choice(&["linear", "radial"], "linear unless given"),
            "angle": number(-180.0, 180.0,
                "Linear: where the colors run, in degrees: 0 left to right, 90 bottom to top"),
            "stops": {"type": "array", "items": stop, "minItems": 2, "maxItems": MAX_STOPS},
        }),
        &["stops"],
    );
    gradient["description"] =
        json!("Radial ones start from the center, or from where the one they replace does");
    gradient
}

/// A fill, or with `width` what paints a line of that width in mm.
pub fn paint_schema(description: &str, takes: Takes, width: Option<Value>) -> Value {
    let mut fields = Map::new();
    fields.insert("color".into(), color_schema());
    if takes.gradient {
        fields.insert("gradient".into(), gradient_schema());
    }
    if takes.generator {
        let mut generator = object(
            json!({
                "id": text(200, "From list_effects"),
                "settings": {"type": "object", "description": "By name, from list_effects"},
            }),
            &["id"],
        );
        generator["description"] = json!("A generated texture");
        fields.insert("generator".into(), generator);
    }
    if takes.none {
        let none = json!({"type": "boolean", "enum": [true], "description": "Nothing drawn"});
        fields.insert("none".into(), none);
    }
    let names: Vec<&str> = fields.keys().map(String::as_str).collect();
    let mut description = format!("{description}. One of: {}", names.join(", "));
    if let Some(width) = width {
        fields.insert("width".into(), width);
        description.push_str("; and its width");
    }
    let mut schema = object(Value::Object(fields), &[]);
    schema["description"] = json!(description);
    schema
}

/// What may paint something, besides a color.
#[derive(Clone, Copy, Default)]
pub struct Takes {
    pub gradient: bool,
    pub generator: bool,
    pub none: bool,
}

/// Checks `value`, found at `at`, against the parts of JSON Schema the tools use.
pub fn check(schema: &Value, value: &Value, at: &str) -> Result<(), String> {
    let shown = if at.is_empty() { "the input" } else { at };
    let types: Vec<&str> = match &schema["type"] {
        Value::Array(all) => all.iter().filter_map(Value::as_str).collect(),
        one => one.as_str().into_iter().collect(),
    };
    let is = |name: &str| match name {
        "object" => value.is_object(),
        "array" => value.is_array(),
        "string" => value.is_string(),
        "boolean" => value.is_boolean(),
        "integer" => value.as_f64().is_some_and(|v| v.fract() == 0.0),
        _ => value.is_number(),
    };
    if !types.iter().any(|t| is(t)) {
        let quoted = quote(value);
        return Err(format!(
            "{shown} must be of type {}, not {quoted}",
            types.join(" or ")
        ));
    }
    if let Some(options) = schema["enum"].as_array()
        && !options.contains(value)
    {
        let options: Vec<String> = options.iter().map(Value::to_string).collect();
        let (quoted, options) = (quote(value), options.join(", "));
        return Err(format!("{shown} can't be {quoted}: it is one of {options}"));
    }
    match value {
        Value::Number(_) => {
            let v = value.as_f64().unwrap_or(f64::NAN);
            let (min, max) = (schema["minimum"].as_f64(), schema["maximum"].as_f64());
            let (min, max) = (min.unwrap_or(f64::MIN), max.unwrap_or(f64::MAX));
            if !(min..=max).contains(&v) {
                let quoted = quote(value);
                return Err(format!("{shown} must be from {min} to {max}, not {quoted}"));
            }
        }
        Value::String(s) => {
            if s.trim().is_empty() {
                return Err(format!("{shown} can't be empty"));
            }
            let max = schema["maxLength"].as_u64().unwrap_or(u64::MAX);
            if s.chars().count() as u64 > max {
                return Err(format!("{shown} is longer than {max} characters"));
            }
        }
        Value::Array(items) => {
            let count = items.len() as u64;
            let min = schema["minItems"].as_u64().unwrap_or(0);
            let max = schema["maxItems"].as_u64().unwrap_or(u64::MAX);
            if count < min || count > max {
                return Err(format!(
                    "{shown} must have {min} to {max} items, not {count}"
                ));
            }
            for (i, item) in items.iter().enumerate() {
                check(&schema["items"], item, &format!("{shown}[{i}]"))?;
            }
        }
        Value::Object(fields) => {
            // One without listed fields is checked by what reads it.
            let Some(known) = schema["properties"].as_object() else {
                return Ok(());
            };
            let path = |name: &str| match at {
                "" => name.to_owned(),
                _ => format!("{at}.{name}"),
            };
            for (name, field) in fields {
                let Some(schema) = known.get(name) else {
                    let known: Vec<&str> = known.keys().map(String::as_str).collect();
                    let (name, known) = (quote(&json!(name)), known.join(", "));
                    let known = if known.is_empty() { "none" } else { &known };
                    return Err(format!("{shown} has no field {name}; its fields: {known}"));
                };
                check(schema, field, &path(name))?;
            }
            let required = schema["required"].as_array().into_iter().flatten();
            for name in required.filter_map(Value::as_str) {
                if !fields.contains_key(name) {
                    return Err(format!("{} is missing", path(name)));
                }
            }
        }
        _ => {}
    }
    Ok(())
}

/// `value` as JSON, so that a text can't be taken for the sentence around it, and cut.
pub fn quote(value: &Value) -> String {
    match value {
        Value::String(s) => json!(cut(s, QUOTED)).to_string(),
        _ => cut(&value.to_string(), QUOTED),
    }
}

/// The first `max` characters of `text` on one line, with "..." when some are left out.
pub fn cut(text: &str, max: usize) -> String {
    let plain = |c: char| if c.is_control() { ' ' } else { c };
    let mut out: String = text.chars().take(max).map(plain).collect();
    if text.chars().nth(max).is_some() {
        out.push_str("...");
    }
    out
}

// ---- Colors and fills ----

/// A color, and the variable it is linked to.
#[derive(Clone, Debug, PartialEq)]
pub struct Paint {
    pub color: [u8; 4],
    pub link: Option<String>,
}

/// What fills a shape, a text or the page, or paints a line.
#[derive(Clone, Debug, PartialEq)]
pub enum Fill {
    Color(Paint),
    Gradient(Gradient),
    Generator(EffectInstance),
    None,
}

impl Fill {
    /// The color variables it is linked to.
    pub fn links(&self) -> Vec<&str> {
        match self {
            Fill::Color(paint) => paint.link.as_deref().into_iter().collect(),
            Fill::Gradient(g) => stop_links(g),
            Fill::Generator(g) => g.links.values().map(String::as_str).collect(),
            Fill::None => Vec::new(),
        }
    }
}

/// The color variables a gradient's stops are linked to.
pub fn stop_links(g: &Gradient) -> Vec<&str> {
    g.stops.iter().filter_map(|s| s.link.as_deref()).collect()
}

/// Reads a color, `$name` being that color variable of `vars`.
pub fn color(vars: &[Variable], text: &str, at: &str) -> Result<Paint, String> {
    if let Some(name) = text.strip_prefix('$') {
        let found = vars.iter().find(|v| v.name == name);
        let Some(color) = found.and_then(|v| v.value.color()) else {
            let colors = vars.iter().filter(|v| v.value.kind() == Kind::Color);
            let names: Vec<String> = colors.take(30).map(|v| cut(&v.name, 80)).collect();
            let known = match names.is_empty() {
                true => "there is none yet, set_variable creates one".to_owned(),
                false => format!("they are {}", json!(names)),
            };
            let quoted = quote(&json!(text));
            return Err(format!("{at}: {quoted} isn't a color variable; {known}"));
        };
        let link = Some(name.to_owned());
        return Ok(Paint { color, link });
    }
    match color_from_hex(text) {
        Some(color) => Ok(Paint { color, link: None }),
        None => Err(format!(
            "{at} can't be {}: it is {COLOR}",
            quote(&json!(text))
        )),
    }
}

/// Reads a fill already checked against [`paint_schema`]; `None` when it gives no paint.
/// `generator` and `radial` are what it has now: the generator keeps the settings left out,
/// and a radial gradient its center and radius, which can't be given.
pub fn fill(
    vars: &[Variable],
    value: &Value,
    generator: Option<&EffectInstance>,
    radial: Option<&Gradient>,
    at: &str,
) -> Result<Option<Fill>, String> {
    let kinds = ["color", "gradient", "generator", "none"];
    let given: Vec<&str> = (kinds.into_iter())
        .filter(|k| value.get(k).is_some())
        .collect();
    let kind = match given[..] {
        [] => return Ok(None),
        [kind] => kind,
        _ => return Err(format!("{at} takes only one of {}", given.join(", "))),
    };
    let v = &value[kind];
    let at = format!("{at}.{kind}");
    Ok(Some(match kind {
        "color" => Fill::Color(color(vars, v.as_str().unwrap_or_default(), &at)?),
        "gradient" => Fill::Gradient(gradient(vars, v, radial, &at)?),
        "generator" => {
            let id = v["id"].as_str().unwrap_or_default();
            let now = generator.filter(|g| g.effect == id);
            let new = || {
                let generator = registry().generator(id)?;
                Some(EffectInstance::generator(generator).with_random_seeds())
            };
            let Some(mut g) = now.cloned().or_else(new) else {
                let id = quote(&v["id"]);
                return Err(format!(
                    "{at}.id: there is no generator {id}; list_effects lists them"
                ));
            };
            settings(vars, &mut g, v.get("settings"), &at)?;
            Fill::Generator(g)
        }
        _ => Fill::None,
    }))
}

fn gradient(
    vars: &[Variable],
    value: &Value,
    now: Option<&Gradient>,
    at: &str,
) -> Result<Gradient, String> {
    let mut out = Gradient::from_color([0, 0, 0, 255]);
    if value["kind"] == "radial" {
        out.kind = GradientKind::Radial;
        if let Some(now) = now.filter(|g| g.kind == GradientKind::Radial) {
            (out.center, out.radius) = (now.center, now.radius);
        }
    }
    out.angle = value["angle"].as_f64().unwrap_or_default() as f32;
    out.stops.clear();
    for (i, stop) in value["stops"].as_array().into_iter().flatten().enumerate() {
        let text = stop["color"].as_str().unwrap_or_default();
        let paint = color(vars, text, &format!("{at}.stops[{i}].color"))?;
        let pos = stop["at"].as_f64().unwrap_or_default() as f32;
        let mut stop = Stop::new(pos, paint.color);
        stop.link = paint.link;
        out.stops.push(stop);
    }
    Ok(out)
}

// ---- Settings of effects and generators ----

/// Gives the effect or generator `inst` these settings; those left out stay.
pub fn settings(
    vars: &[Variable],
    inst: &mut EffectInstance,
    given: Option<&Value>,
    at: &str,
) -> Result<(), String> {
    let Some(given) = given.and_then(Value::as_object).filter(|g| !g.is_empty()) else {
        return Ok(());
    };
    let Some(specs) = registry().params_of(&inst.effect) else {
        return Err(format!(
            "{at}: its plugin isn't installed, so its settings can't change"
        ));
    };
    for (id, value) in given {
        let Some(spec) = specs.iter().find(|s| s.id == *id) else {
            let known: Vec<&str> = specs.iter().map(|s| s.id.as_str()).collect();
            let (id, known) = (quote(&json!(id)), known.join(", "));
            return Err(format!("{at} has no setting {id}; its settings: {known}"));
        };
        let at = format!("{at}.settings.{id}");
        check(&setting_schema(spec), value, &at)?;
        let mut value = value.clone();
        if matches!(spec.kind, ParamKind::Color { .. }) {
            let paint = color(vars, value.as_str().unwrap_or_default(), &at)?;
            value = json!(color_to_hex(paint.color));
            match paint.link {
                Some(name) => inst.links.insert(id.clone(), name),
                None => inst.links.remove(id),
            };
        }
        inst.params.insert(id.clone(), value);
    }
    Ok(())
}

/// An f32 as written, 0.1 rather than 0.10000000149.
pub fn exact(v: f32) -> f64 {
    v.to_string().parse().unwrap_or_default()
}

/// What a setting takes.
pub fn setting_schema(spec: &ParamSpec) -> Value {
    let label = &spec.label;
    let with_unit = |unit: &str| match unit.trim() {
        "" => label.clone(),
        unit => format!("{label}, in {unit}"),
    };
    let mut schema = match &spec.kind {
        ParamKind::Float { min, max, unit, .. } => {
            number(exact(*min), exact(*max), &with_unit(unit))
        }
        ParamKind::Int { min, max, unit, .. } => json!({
            "type": "integer", "minimum": min, "maximum": max, "description": with_unit(unit),
        }),
        ParamKind::Bool { .. } => flag(label),
        ParamKind::Color { .. } => json!({
            "type": "string", "maxLength": 200, "description": format!("{label}, a color"),
        }),
        ParamKind::Choice { options, .. } => {
            let ids: Vec<&String> = options.iter().map(|(id, _)| id).collect();
            choice(&ids, label)
        }
        ParamKind::Curve { .. } => json!({
            "type": "array", "minItems": 4, "maxItems": 4,
            "items": {"type": "number", "minimum": 0, "maximum": 1},
            "description": format!("{label}, an easing curve as CSS's cubic-bezier"),
        }),
    };
    schema["default"] = match &spec.kind {
        ParamKind::Float { default, .. } => json!(exact(*default)),
        _ => spec.default_value(),
    };
    schema
}
