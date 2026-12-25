use std::collections::BTreeMap;

pub struct Request {
    pub url: String,
    pub headers: Vec<(String, String)>,
}

pub struct RequestBuilder {
    path: String,
    headers: Vec<(String, String)>,
    params: BTreeMap<String, String>,
}

impl RequestBuilder {
    pub fn new(path: &str) -> Self {
        RequestBuilder {
            path: path.to_string(),
            headers: Vec::new(),
            params: BTreeMap::new(),
        }
    }

    pub fn header(mut self, name: &str, value: &str) -> Self {
        self.headers.push((name.into(), value.into()));
        self
    }

    pub fn query(mut self, name: &str, value: &str) -> Self {
        self.params.insert(name.into(), value.into());
        self
    }

    pub fn build(self) -> Request {
        let query: Vec<String> = self
            .params
            .iter()
            .map(|(k, v)| format!("{}={}", k, v))
            .collect();
        Request {
            url: format!("{}?{}", self.path, query.join("&")),
            headers: self.headers,
        }
    }
}
