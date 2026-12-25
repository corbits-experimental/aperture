//! Types, as the project's own TypeScript compiler sees them.
//!
//! Runs `node` with the `typescript` package installed in the project, which
//! is that project's code: it answers only in projects the user trusts.

use aperture_model::*;
use aperture_module_api::*;
use aperture_sidecar::{Command, call};
use serde_json::{Value, json};

const SCRIPT: &str = include_str!("sidecar.mjs");

pub struct Compiler { pub trusted: bool }
const ANSWER: Limit = Limit::new("compiler_seconds", 120, "How long the TypeScript compiler may take to answer a question.").within(1, 1_000_000);
const COST: Limit = Limit::new("compiler_cost_seconds", 900, "The same for `cost`, which checks the whole project.").within(1, 1_000_000);
const OUTPUT: Limit = Limit::new("compiler_output_mb", 64, "The longest answer of the TypeScript compiler that is read.").within(1, 10_000);
const MANY: &str = "file, directory or glob";
pub const LIMITS: &[&Limit] = &[&ANSWER, &COST, &OUTPUT];
impl LanguageExtension for Compiler {
    fn language(&self) -> &'static str { "typescript" }
    fn commands(&self) -> Vec<Manifest> {
        vec![
            Manifest::new("type", "What type is this, with its members and signatures?").param("at", "path:line:column", "").about().param("members", "most members to list", 50u64),
            Manifest::new("exports", "What does this file export, with full types?").param("path", "file", ""),
            Manifest::new("assignable", "Can a value of one type be used as the other?").param("from", "path:line:column of the value or type", "").param("to", "path:line:column in the same file", ""),
            Manifest::new("diagnostics", "What does the compiler report?").param("path", MANY, ""),
            Manifest::new("overloads", "Which functions are overloaded, and which overloads can never be chosen or could be merged?").param("path", MANY, ""),
            Manifest::new("cost", "Which files, expressions and types make type checking slow? Runs a full check.").param("project", "tsconfig file", "tsconfig.json").about().param("limit", "rows per list", 15u64),
            Manifest::new("any", "Where does type checking silently stop because a name is `any`?").param("path", MANY, "").param("limit", "most places to list; the counts by file are complete", 200u64),
            Manifest::new("floating", "Which statements start a promise and neither wait for it nor handle its failure? As typescript-eslint defines it.").param("path", MANY, ""),
        ]
    }
    fn run(&self, a: &Asked) -> Result<Value> {
        if !self.trusted { return Err(Error::invalid("this runs the TypeScript compiler that is installed in the project, which is the project's own code; if you trust it, run `aperture trust`, or add `--trust` for this once")); }
        let argv = ["node", "--input-type=module", "-e", SCRIPT].map(String::from).to_vec();
        let (limit, name) = if a.command == "cost" { (&COST, COST.name) } else { (&ANSWER, ANSWER.name) };
        let c = Command { name: "typescript".into(), argv, timeout: a.limits.of(limit), raise: name, output: a.limits.of(&OUTPUT) };
        let v = call(a.root, &c, &json!({ "root": a.root, "command": a.command, "params": a.params.0, "files": a.files }), a.progress)?;
        Ok(v.get("answer").cloned().unwrap_or(Value::Null))
    }
}
