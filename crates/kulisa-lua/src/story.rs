//! The story host: runs the Luau parts of `.kulisa` scripts.
//!
//! Two layers: story variables (saved) and constants (not saved). `$` lines and lua:
//! blocks inside labels run with the variables table as their environment, so their
//! assignments are story state. `define`s and top-level `lua:` blocks (helpers, setup)
//! write constants. Lookups chain variables -> constants -> globals.
//!
//! `persistent` is a constant table (data kept across playthroughs): never snapshotted, so
//! saves and rollback leave it alone; the game stores and loads it.

use kulisa_core::Value;
use kulisa_story::ast::PERSISTENT;
use kulisa_story::{Chunk, Diagnostics, Host, Program};
use mlua::{Function, Lua, Table, Value as LuaValue};

pub struct StoryHost {
    lua: Lua,
    vars: Table,
    consts: Table,
    /// `persistent`: data kept across playthroughs and saves. A constant, so snapshots,
    /// saves and rollback never touch it; the game stores it (see `kulisa.save.setup`).
    persistent: Table,
    compiled: Vec<Function>,
    /// Registered script state: name -> { save = fn, load = fn }.
    registry: Table,
}

const MAX_DEPTH: usize = 64;

/// Converts a Luau value to plain data. `strict` refuses functions and userdata (saves);
/// otherwise they become a placeholder string (expression results).
pub(crate) fn to_value(v: &LuaValue, path: &str, strict: bool, depth: usize) -> Result<Value, String> {
    if depth > MAX_DEPTH {
        return Err(format!("`{path}` is nested too deeply (or refers to itself)"));
    }
    Ok(match v {
        LuaValue::Nil => Value::Nil,
        LuaValue::Boolean(b) => Value::Bool(*b),
        // mlua's Luau integer is i32 or i64 depending on configuration.
        #[allow(clippy::unnecessary_cast)]
        LuaValue::Integer(i) => Value::Int(*i as i64),
        LuaValue::Number(n) if n.fract() == 0.0 && n.abs() < 9.0e15 => Value::Int(*n as i64),
        LuaValue::Number(n) => Value::Float(*n),
        LuaValue::String(s) => Value::Str(s.to_string_lossy()),
        LuaValue::Table(t) => {
            let len = t.raw_len();
            let pairs: Vec<(LuaValue, LuaValue)> =
                t.pairs().collect::<mlua::Result<_>>().map_err(|e| e.to_string())?;
            if len > 0 && pairs.len() == len {
                let mut list = Vec::with_capacity(len);
                for i in 1..=len {
                    let item: LuaValue = t.raw_get(i).map_err(|e| e.to_string())?;
                    list.push(to_value(&item, &format!("{path}[{i}]"), strict, depth + 1)?);
                }
                Value::List(list)
            } else {
                let mut map = std::collections::BTreeMap::new();
                for (k, item) in pairs {
                    let key = match &k {
                        LuaValue::String(s) => s.to_string_lossy(),
                        LuaValue::Integer(i) => i.to_string(),
                        LuaValue::Number(n) => n.to_string(),
                        _ if strict => {
                            return Err(format!(
                                "`{path}` has a {} key; only string and number keys can be saved",
                                k.type_name()
                            ));
                        }
                        _ => continue,
                    };
                    let item = to_value(&item, &format!("{path}.{key}"), strict, depth + 1)?;
                    map.insert(key, item);
                }
                Value::Map(map)
            }
        }
        other if strict => {
            return Err(format!(
                "story variable `{path}` holds a {}; only plain data (nil, booleans, numbers, strings, tables) can be saved",
                other.type_name()
            ));
        }
        other => Value::Str(format!("[{}]", other.type_name())),
    })
}

/// `table` (a story's `persistent`) as plain data: always a map, so it reads back as fields.
pub(crate) fn persistent_data(table: &Table) -> Result<Value, String> {
    match to_value(&LuaValue::Table(table.clone()), PERSISTENT, true, 0)? {
        Value::List(items) => {
            Ok(Value::Map(items.into_iter().enumerate().map(|(i, v)| ((i + 1).to_string(), v)).collect()))
        }
        v => Ok(v),
    }
}

/// Sets the fields of stored persistent `data` on `table`: stored values win over what the
/// table holds, and fields only the table has stay.
pub(crate) fn merge_persistent(lua: &Lua, table: &Table, data: &Value) -> mlua::Result<()> {
    if let Value::Map(m) = data {
        for (k, v) in m {
            table.raw_set(k.as_str(), from_value(lua, v)?)?;
        }
    }
    Ok(())
}

pub(crate) fn from_value(lua: &Lua, v: &Value) -> mlua::Result<LuaValue> {
    Ok(match v {
        Value::Nil => LuaValue::Nil,
        Value::Bool(b) => LuaValue::Boolean(*b),
        Value::Int(i) => LuaValue::Number(*i as f64),
        Value::Float(f) => LuaValue::Number(*f),
        Value::Str(s) => LuaValue::String(lua.create_string(s)?),
        Value::Bytes(b) => LuaValue::String(lua.create_string(b)?),
        Value::List(l) => {
            let t = lua.create_table_with_capacity(l.len(), 0)?;
            for (i, item) in l.iter().enumerate() {
                t.raw_set(i + 1, from_value(lua, item)?)?;
            }
            LuaValue::Table(t)
        }
        Value::Map(m) => {
            let t = lua.create_table_with_capacity(0, m.len())?;
            for (k, item) in m {
                t.raw_set(k.as_str(), from_value(lua, item)?)?;
            }
            LuaValue::Table(t)
        }
    })
}

/// The text of a Luau error, which starts with where it happened (see [`Chunk::locate`]).
pub(crate) fn message(e: &mlua::Error) -> String {
    match e {
        mlua::Error::CallbackError { cause, .. } => cause.to_string(),
        mlua::Error::RuntimeError(message) | mlua::Error::SyntaxError { message, .. } => message.clone(),
        e => e.to_string(),
    }
}

impl StoryHost {
    /// A host on `lua`. Adds `Character(name, options)` for `define` lines.
    pub fn new(lua: &Lua) -> mlua::Result<Self> {
        let vars = lua.create_table()?;
        let consts = lua.create_table()?;
        let inherit = |parent: Table| -> mlua::Result<Table> {
            let meta = lua.create_table()?;
            meta.raw_set("__index", parent)?;
            Ok(meta)
        };
        consts.set_metatable(Some(inherit(lua.globals())?))?;
        vars.set_metatable(Some(inherit(consts.clone())?))?;
        consts.raw_set(
            "Character",
            lua.create_function(|lua, (name, opts): (String, Option<Table>)| {
                let t = lua.create_table()?;
                if let Some(opts) = opts {
                    crate::game::check_character(lua, &opts);
                    for pair in opts.pairs::<LuaValue, LuaValue>() {
                        let (k, v) = pair?;
                        t.raw_set(k, v)?;
                    }
                }
                t.raw_set("name", name)?;
                Ok(t)
            })?,
        )?;
        let persistent = lua.create_table()?;
        consts.raw_set(PERSISTENT, persistent.clone())?;
        Ok(Self {
            lua: lua.clone(),
            vars,
            consts,
            persistent,
            compiled: Vec::new(),
            registry: lua.create_table()?,
        })
    }

    /// Compiles every chunk of `program`; Luau syntax errors come back as story diagnostics,
    /// and a story that is already running keeps its code.
    pub fn prepare(&mut self, program: &Program) -> Result<(), Diagnostics> {
        let init: std::collections::HashSet<_> = program.init.iter().copied().collect();
        let mut compiled = Vec::with_capacity(program.chunks.len());
        let mut errors = Vec::new();
        for chunk in &program.chunks {
            let env = if init.contains(&chunk.id) { &self.consts } else { &self.vars };
            let code = self.lua.load(chunk.luau()).set_name(chunk.name()).set_environment(env.clone());
            match code.into_function() {
                Ok(f) => compiled.push(f),
                Err(e) => errors.push(chunk.syntax_error(&message(&e))),
            }
        }
        if !errors.is_empty() {
            return Err(Diagnostics(errors));
        }
        self.compiled = compiled;
        Ok(())
    }

    fn function(&self, chunk: &Chunk) -> Result<&Function, String> {
        self.compiled
            .get(chunk.id as usize)
            .ok_or_else(|| "chunk was not compiled; call `prepare` with this program first".to_string())
    }

    fn call(&self, chunk: &Chunk) -> Result<LuaValue, String> {
        self.function(chunk)?.call::<LuaValue>(()).map_err(|e| message(&e))
    }

    /// A story variable, for tests and debugging.
    pub fn var(&self, name: &str) -> Value {
        let v: LuaValue = self.vars.raw_get(name).unwrap_or(LuaValue::Nil);
        to_value(&v, name, false, 0).unwrap_or_default()
    }

    /// The story variables table (what `$` lines read and write).
    pub fn vars(&self) -> &Table {
        &self.vars
    }

    /// The `persistent` table stories read and write (live: changes show at once).
    pub fn persistent(&self) -> &Table {
        &self.persistent
    }

    /// The `persistent` table as plain data, to store; an error names a value that is not
    /// plain data.
    pub fn persistent_data(&self) -> Result<Value, String> {
        persistent_data(&self.persistent)
    }

    /// Makes `value` visible to story chunks as a constant (helpers, data).
    pub fn define_value(&self, name: &str, value: LuaValue) -> mlua::Result<()> {
        self.consts.raw_set(name, value)
    }

    /// Registers script state that takes part in checkpoints and saves: `save()` returns
    /// plain data, `load(data)` restores it.
    pub fn register_state(&self, name: &str, save: Function, load: Function) -> mlua::Result<()> {
        let entry = self.lua.create_table()?;
        entry.raw_set("save", save)?;
        entry.raw_set("load", load)?;
        self.registry.raw_set(name, entry)
    }
}

impl Host for StoryHost {
    fn define(&mut self, name: &str, chunk: &Chunk) -> Result<(), String> {
        let v = self.call(chunk)?;
        self.consts.raw_set(name, v).map_err(|e| e.to_string())
    }

    fn set_default(&mut self, name: &str, chunk: &Chunk) -> Result<(), String> {
        if let Some(field) = name.strip_prefix("persistent.") {
            let current: LuaValue = self.persistent.raw_get(field).map_err(|e| e.to_string())?;
            if current.is_nil() {
                let v = self.call(chunk)?;
                to_value(&v, name, true, 0)?;
                self.persistent.raw_set(field, v).map_err(|e| e.to_string())?;
            }
            return Ok(());
        }
        let current: LuaValue = self.vars.raw_get(name).map_err(|e| e.to_string())?;
        if current.is_nil() {
            let v = self.call(chunk)?;
            self.vars.raw_set(name, v).map_err(|e| e.to_string())?;
        }
        Ok(())
    }

    fn set(&mut self, name: &str, value: Value) -> Result<(), String> {
        let v = from_value(&self.lua, &value).map_err(|e| e.to_string())?;
        self.vars.raw_set(name, v).map_err(|e| e.to_string())
    }

    fn eval(&mut self, chunk: &Chunk) -> Result<Value, String> {
        let v = self.call(chunk)?;
        to_value(&v, &chunk.source, false, 0)
    }

    fn exec(&mut self, chunk: &Chunk) -> Result<(), String> {
        self.call(chunk).map(|_| ())
    }

    fn fill(&self, parts: &[(String, bool)]) -> String {
        kulisa_text::fill(parts)
    }

    /// `{ vars = <story variables>, state = { <registered name> = <its save()> } }`.
    fn snapshot(&mut self) -> Result<Value, String> {
        if !self.vars.raw_get::<LuaValue>(PERSISTENT).map_err(|e| e.to_string())?.is_nil() {
            return Err("`persistent` holds the data kept across playthroughs; set its fields (`persistent.seen_ending = true`) instead of replacing it".into());
        }
        // Not part of the snapshot, but checked here so a value that cannot be kept is
        // reported at the story line that stored it.
        self.persistent_data()?;
        let vars = to_value(&LuaValue::Table(self.vars.clone()), "story", true, 0)?;
        let vars = if let Value::List(_) = vars { Value::map() } else { vars };
        let mut state = std::collections::BTreeMap::new();
        for pair in self.registry.pairs::<String, Table>() {
            let (name, entry) = pair.map_err(|e| e.to_string())?;
            let save: Function = entry.raw_get("save").map_err(|e| e.to_string())?;
            let data: LuaValue = save.call(()).map_err(|e| format!("state `{name}`: save failed: {e}"))?;
            state.insert(name.clone(), to_value(&data, &name, true, 0)?);
        }
        Ok(Value::map().with("vars", vars).with("state", Value::Map(state)))
    }

    fn restore(&mut self, snapshot: &Value) -> Result<(), String> {
        self.vars.clear().map_err(|e| e.to_string())?;
        if let Value::Map(m) = snapshot.get("vars") {
            for (k, v) in m {
                let v = from_value(&self.lua, v).map_err(|e| e.to_string())?;
                self.vars.raw_set(k.as_str(), v).map_err(|e| e.to_string())?;
            }
        }
        for pair in self.registry.pairs::<String, Table>() {
            let (name, entry) = pair.map_err(|e| e.to_string())?;
            let data = snapshot.get("state").get(&name);
            let load: Function = entry.raw_get("load").map_err(|e| e.to_string())?;
            let data = from_value(&self.lua, data).map_err(|e| e.to_string())?;
            load.call::<()>(data).map_err(|e| format!("state `{name}`: load failed: {e}"))?;
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use super::*;
    use kulisa_story::{Event, Vm, compile};

    fn setup(src: &str) -> (Vm, StoryHost) {
        setup_files(&[("t.kulisa", src)])
    }

    fn setup_files(files: &[(&str, &str)]) -> (Vm, StoryHost) {
        let program = compile(files).unwrap_or_else(|e| panic!("{e}"));
        let lua = Lua::new();
        let mut host = StoryHost::new(&lua).unwrap();
        host.prepare(&program).unwrap_or_else(|e| panic!("{e}"));
        let mut vm = Vm::new(Arc::new(program));
        vm.start(&mut host, "start").unwrap();
        (vm, host)
    }

    fn say(vm: &mut Vm, h: &mut StoryHost) -> String {
        loop {
            match vm.next(h).unwrap() {
                Event::Say(l) => return l.text,
                Event::End => return "end".into(),
                _ => {}
            }
        }
    }

    const STORY: &str = r##"define mila = Character("Mila", { color = "#e8a0bf" })
default trust = 0
default bag = { "key", "map" }

lua:
    function greet(n) return "hi " .. n end

label start:
    $ trust += 2
    if trust > 1 and #bag == 2:
        mila "[greet(mila.name)], trust [trust], [bag[2]]."
    "Done."
"##;

    #[test]
    fn runs_luau_in_stories() {
        let (mut vm, mut h) = setup(STORY);
        let Event::Say(line) = vm.next(&mut h).unwrap() else { panic!() };
        assert_eq!(line.text, "hi Mila, trust 2, map.");
        let who = line.who.unwrap();
        assert_eq!(who.data.get("color").as_str(), Some("#e8a0bf"));
        assert_eq!(h.var("trust"), Value::Int(2));
        assert_eq!(say(&mut vm, &mut h), "Done.");
    }

    #[test]
    fn defines_and_defaults_call_helpers() {
        let src = "define HELLO = greet(\"Mila\")\ndefault last = greet(\"Sam\")\n\nlua:\n    function greet(n) return \"hi \" .. n end\n\nlabel start:\n    \"[HELLO], [last]\"\n";
        let (mut vm, mut h) = setup(src);
        assert_eq!(say(&mut vm, &mut h), "hi Mila, hi Sam");
    }

    /// What `kulisa import` writes for Python's conditions must branch as Ren'Py does.
    #[test]
    fn imported_conditions_branch_as_in_python() {
        const SCRIPT: &str = r#"
default points = 0
default name = ""
default bag = []
default met = False

label start:
    if points or name or bag or met or points % 2:
        "wrong"
    elif not points and not name and not bag and bag == []:
        "all empty"
    $ name = name or "Sam"
    $ points = 7
    if 5 <= points < 10 and points and name:
        "[name] has [points]"
    if 1 < points < 5 or not name:
        "wrong"
    $ met = True
    if met and not bag and "a" in name:
        "met"
    return
"#;
        let dir = std::env::temp_dir().join(format!("kulisa-renpy-truth-{}", std::process::id()));
        std::fs::create_dir_all(dir.join("game")).unwrap();
        std::fs::write(dir.join("game/script.rpy"), SCRIPT).unwrap();
        let game = kulisa_renpy::import(&dir);
        std::fs::remove_dir_all(&dir).unwrap();
        let game = game.unwrap();
        let files: Vec<(&str, &str)> = game.stories.iter().map(|(p, s)| (p.as_str(), s.as_str())).collect();
        let (mut vm, mut h) = setup_files(&files);
        assert_eq!(say(&mut vm, &mut h), "all empty");
        assert_eq!(say(&mut vm, &mut h), "Sam has 7");
        assert_eq!(say(&mut vm, &mut h), "met");
        assert_eq!(say(&mut vm, &mut h), "end");
    }

    #[test]
    fn snapshots_only_story_variables() {
        let (mut vm, mut h) = setup(STORY);
        vm.next(&mut h).unwrap();
        let snap = h.snapshot().unwrap();
        let vars = snap.get("vars");
        assert_eq!(vars.get("trust"), &Value::Int(2));
        assert_eq!(vars.get("bag"), &Value::List(vec!["key".into(), "map".into()]));
        assert_eq!(vars.get("mila"), &Value::Nil, "defines are constants, not saved");
        assert_eq!(vars.get("greet"), &Value::Nil, "top-level lua: helpers are constants, not saved");
        h.restore(&Value::map().with("vars", Value::map().with("trust", 9i64))).unwrap();
        assert_eq!(h.var("trust"), Value::Int(9));
        assert_eq!(h.var("bag"), Value::Nil);
    }

    #[test]
    fn rollback_restores_luau_state() {
        let (mut vm, mut h) = setup("default n = 0\nlabel start:\n    \"a\"\n    $ n += 1\n    \"b [n]\"\n");
        assert_eq!(say(&mut vm, &mut h), "a");
        assert_eq!(say(&mut vm, &mut h), "b 1");
        vm.rollback(&mut h).unwrap();
        assert_eq!(h.var("n"), Value::Int(0));
        assert_eq!(say(&mut vm, &mut h), "a");
        assert_eq!(say(&mut vm, &mut h), "b 1");
    }

    #[test]
    fn registered_state_rolls_back_with_the_story() {
        let (mut vm, mut h) = setup(
            "label start:
    \"a\"
    \"b\"
",
        );
        let lua = h.lua.clone();
        lua.load("inventory = { coins = 1 }").exec().unwrap();
        let save: Function =
            lua.load("return function() return { coins = inventory.coins } end").eval().unwrap();
        let load: Function =
            lua.load("return function(t) inventory.coins = t and t.coins or 0 end").eval().unwrap();
        h.register_state("inventory", save, load).unwrap();
        assert_eq!(say(&mut vm, &mut h), "a");
        lua.load("inventory.coins = 50").exec().unwrap();
        assert_eq!(say(&mut vm, &mut h), "b");
        vm.rollback(&mut h).unwrap();
        let coins: i64 = lua.load("return inventory.coins").eval().unwrap();
        assert_eq!(coins, 1, "registered state rolled back");
        let saved = vm.save().unwrap();
        assert_eq!(saved.get("vars").get("state").get("inventory").get("coins"), &Value::Int(1));
    }

    #[test]
    fn persistent_is_outside_snapshots_and_rollback() {
        let src = "default persistent.runs = 0\ndefault n = 0\nlabel start:\n    \"a\"\n    $ persistent.runs += 1\n    $ n += 1\n    $ persistent.endings = persistent.endings or {}\n    $ persistent.endings.good = true\n    \"b [persistent.runs] [persistent.missing]\"\n";
        let (mut vm, mut h) = setup(src);
        assert_eq!(say(&mut vm, &mut h), "a");
        assert_eq!(say(&mut vm, &mut h), "b 1 nil", "unset fields read nil");
        let snap = h.snapshot().unwrap();
        assert_eq!(snap.get("vars").get("persistent"), &Value::Nil, "not part of saves");
        vm.rollback(&mut h).unwrap();
        assert_eq!(h.var("n"), Value::Int(0), "story variables roll back");
        let data = h.persistent_data().unwrap();
        assert_eq!(data.get("runs"), &Value::Int(1), "persistent data does not");
        assert_eq!(data.get("endings").get("good"), &Value::Bool(true));
        // Starting again (a new game) keeps it, and defaults only fill fields that are unset.
        vm.start(&mut h, "start").unwrap();
        assert_eq!(say(&mut vm, &mut h), "a");
        assert_eq!(say(&mut vm, &mut h), "b 2 nil");
        // Stored data merges in over what the story holds.
        let lua = h.lua.clone();
        merge_persistent(&lua, h.persistent(), &Value::map().with("runs", 7i64)).unwrap();
        assert_eq!(h.persistent_data().unwrap().get("runs"), &Value::Int(7));
        assert_eq!(h.persistent_data().unwrap().get("endings").get("good"), &Value::Bool(true));
    }

    #[test]
    fn persistent_holds_plain_data_and_cannot_be_replaced() {
        let (mut vm, mut h) = setup("label start:\n    $ persistent.cb = print\n    \"x\"\n");
        let err = vm.next(&mut h).unwrap_err();
        assert!(err.message.contains("`persistent.cb` holds a function"), "{err}");
        assert_eq!(err.loc.unwrap().line, 3, "reported at the line that waits after it");
        let (mut vm, mut h) = setup("label start:\n    $ persistent = {}\n    \"x\"\n");
        let err = vm.next(&mut h).unwrap_err();
        assert!(err.message.contains("set its fields"), "{err}");
    }

    #[test]
    fn refuses_unsaveable_variables() {
        let (mut vm, mut h) = setup("label start:\n    $ cb = function() end\n    \"x\"\n");
        let err = vm.next(&mut h).unwrap_err();
        assert!(err.message.contains("story variable `story.cb` holds a function"), "{err}");
    }

    #[test]
    fn luau_errors_point_into_the_story() {
        let program = compile(&[(
            "t.kulisa",
            "label start:\n    $ trust +=\n    lua:\n        local a = 1\n        a = = 2\n",
        )])
        .unwrap();
        let mut host = StoryHost::new(&Lua::new()).unwrap();
        let errs = host.prepare(&program).unwrap_err();
        assert_eq!(errs.0.len(), 2, "{errs}");
        assert_eq!((errs.0[0].loc.line, errs.0[0].loc.col), (2, 7));
        assert!(errs.0[0].message.starts_with("Luau:"), "{}", errs.0[0].message);
        assert_eq!(errs.0[1].loc.line, 5, "second line of the lua: block");

        let (mut vm, mut h) = setup("label start:\n    $ missing_function()\n");
        let err = vm.next(&mut h).unwrap_err().to_string();
        assert_eq!(err, "t.kulisa:2:7: error: attempt to call a nil value");
    }

    #[test]
    fn errors_in_blocks_and_helpers_name_their_lines() {
        // A block's error is on its own line, not the block's first.
        let (mut vm, mut h) =
            setup("label start:\n    lua:\n        local a = 1\n        missing_function()\n    \"x\"\n");
        let err = vm.next(&mut h).unwrap_err().to_string();
        assert_eq!(err, "t.kulisa:4:9: error: attempt to call a nil value");

        // A helper's error shows where the story called it, with the helper's place.
        let helpers = "# Helpers.\n\nlua:\n    function pay(n)\n        return n + nil\n    end\n";
        let story = "label start:\n    $ gold = pay(1)\n    \"x\"\n";
        let program = compile(&[("helpers.kulisa", helpers), ("t.kulisa", story)]).unwrap();
        let mut host = StoryHost::new(&Lua::new()).unwrap();
        host.prepare(&program).unwrap();
        let mut vm = Vm::new(std::sync::Arc::new(program));
        vm.start(&mut host, "start").unwrap();
        let err = vm.next(&mut host).unwrap_err().to_string();
        assert!(err.starts_with("t.kulisa:2:7: error: helpers.kulisa:5: attempt to perform"), "{err}");
    }
}
