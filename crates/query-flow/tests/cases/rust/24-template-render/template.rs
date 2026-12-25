use std::collections::HashMap;

pub fn render(template: &str, vars: &HashMap<&str, String>) -> String {
    let mut output = template.to_string();
    for (name, value) in vars {
        let placeholder = format!("{{{}}}", name);
        output = output.replace(&placeholder, value);
    }
    output
}
