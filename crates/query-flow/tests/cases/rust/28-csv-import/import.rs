use std::collections::HashMap;

pub struct Row {
    pub name: String,
    pub team: String,
    pub note: String,
}

pub fn parse(data: &str) -> Vec<Row> {
    data.lines()
        .skip(1)
        .filter_map(|line| {
            let mut cells = line.split(',').map(str::to_string);
            Some(Row {
                name: cells.next()?,
                team: cells.next()?,
                note: cells.next()?,
            })
        })
        .collect()
}

pub fn notes_by_team(rows: &[Row]) -> HashMap<&str, Vec<&str>> {
    let mut grouped: HashMap<&str, Vec<&str>> = HashMap::new();
    for row in rows {
        grouped.entry(&row.team).or_default().push(&row.note);
    }
    grouped
}
