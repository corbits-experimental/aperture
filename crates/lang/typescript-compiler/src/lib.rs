//! Types, as the project's own TypeScript compiler sees them.
//!
//! Runs `node` with the `typescript` package installed in the project, which
//! is that project's code: load this only for projects the user trusts.

use aperture_model::*;
use aperture_module_api::*;
use aperture_sidecar::{Command, call};
use serde_json::{Value, json};
use std::path::Path;

const SCRIPT: &str = include_str!("sidecar.mjs");

pub struct Compiler;
const ANSWER: Limit = Limit::new("compiler_seconds", 120, "How long the TypeScript compiler may take to answer a question.").within(1, 1_000_000);
const COST: Limit = Limit::new("compiler_cost_seconds", 900, "The same for `cost`, which checks the whole project.").within(1, 1_000_000);
const OUTPUT: Limit = Limit::new("compiler_output_mb", 64, "The longest answer of the TypeScript compiler that is read.").within(1, 10_000);
pub const LIMITS: &[&Limit] = &[&ANSWER, &COST, &OUTPUT];
impl LanguageExtension for Compiler {
    fn language(&self) -> &'static str { "typescript" }
    fn commands(&self) -> Vec<Manifest> {
        vec![
            Manifest::new("type", "What type is this, with its members and signatures?").param("at", "path:line:column", "").param("members", "most members to list", 50u64),
            Manifest::new("exports", "What does this file export, with full types?").param("path", "file", ""),
            Manifest::new("assignable", "Can a value of one type be used as the other?").param("from", "path:line:column of the value or type", "").param("to", "path:line:column in the same file", ""),
            Manifest::new("diagnostics", "What does the compiler report for this file?").param("path", "file", ""),
            Manifest::new("overloads", "Which functions in this file are overloaded, and which overloads can never be chosen or could be merged?").param("path", "file", ""),
            Manifest::new("cost", "Which files, expressions and types make type checking slow? Runs a full check.").param("project", "tsconfig file", "tsconfig.json").param("limit", "rows per list", 15u64),
            Manifest::new("any", "Where does type checking silently stop because a name is `any`?").param("path", "file", ""),
        ]
    }
    fn run(&self, root: &Path, command: &str, params: &Params, limits: &Limits) -> Result<Value> {
        let needed = self.commands().into_iter().filter(|m| m.id == command).flat_map(|m| m.params).find(|p| p.default == "" && params.0.get(&p.name).is_none_or(|v| v == ""));
        if let Some(p) = needed { return Err(Error::Invalid(format!("{command} needs `{}`: {}", p.name, p.help))); }
        let argv = ["node", "--input-type=module", "-e", SCRIPT].map(String::from).to_vec();
        let v = call(root, &Command { name: "typescript".into(), argv, timeout: limits.of(if command == "cost" { &COST } else { &ANSWER }), output: limits.of(&OUTPUT) }, &json!({ "root": root, "command": command, "params": params.0 }))?;
        Ok(v.get("answer").cloned().unwrap_or(Value::Null))
    }
}
