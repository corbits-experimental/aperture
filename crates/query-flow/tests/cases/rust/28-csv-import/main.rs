mod lab;
use lab::{sink, source};
mod import;

fn main() {
    let secret_note = source();
    let data = format!("name,team,note\nRiya,core,{}\nTom,web,on leave", secret_note);
    let rows = import::parse(&data);

    for row in &rows {
        if row.team == "web" {
            sink("web-note", &row.note);
        }
    }

    let by_team = import::notes_by_team(&rows);
    sink("core-notes", by_team.get("core"));
    sink("web-notes", by_team.get("web"));
}
