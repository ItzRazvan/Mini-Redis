use std::collections::HashMap;

struct Redis {
    db: HashMap<String, String>,
}

impl Redis {
    fn new() -> Self {
        Redis { db: HashMap::new() }
    }

    fn set(&mut self, key: String, value: String) -> bool {
        self.db.insert(key, value).is_some()
    }

    fn get(&self, search: &str) -> Option<&str> {
        self.db.get(search).map(|string| string.as_str())
    }

    fn del(&mut self, key: &str) -> bool {
        self.db.remove(key).is_some()
    }

    fn get_all(&self) -> Vec<(&str, &str)> {
        self.db
            .iter()
            .map(|(key, value)| (key.as_str(), value.as_str()))
            .collect()
    }

    fn len(&self) -> usize {
        self.db.len()
    }
}

fn main() {
    let mut redis: Redis = Redis::new();
    redis.set("name".to_string(), "Razvan".to_string());

    match redis.get("name") {
        Some(value) => println!("{}", value),
        None => println!("Key doesn't exist"),
    }

    redis.del("name");
    redis.set("cine".to_string(), "Razvan".to_string());

    let all: Vec<(&str, &str)> = redis.get_all();
    for (key, pair) in all {
        println!("{}: {}", key, pair);
    }

    println!("{}", redis.len());
}
