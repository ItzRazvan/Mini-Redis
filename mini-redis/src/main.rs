use std::collections::HashMap;
use std::fmt;
use std::thread;
use std::time::{Duration, Instant};

enum Ttl {
    Missing,
    Persistent,
    Seconds(f64),
}

impl std::fmt::Display for Ttl {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Ttl::Missing => write!(f, "missing"),
            Ttl::Persistent => write!(f, "persistent"),
            Ttl::Seconds(seconds) => write!(f, "{:.2}s", seconds),
        }
    }
}

enum Result {
    Ok,
    NotInteger,
    NotList,
    Missing,
    Ttl(Ttl),
}

impl fmt::Display for Result {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Result::Ok => write!(f, "ok"),
            Result::NotInteger => write!(f, "not integer"),
            Result::NotList => write!(f, "not list"),
            Result::Missing => write!(f, "missing"),
            Result::Ttl(ttl) => write!(f, "{ttl}"),
        }
    }
}

enum Value {
    String(String),
    Integer(i64),
    List(Vec<String>),
}

impl From<String> for Value {
    fn from(value: String) -> Self {
        Value::String(value)
    }
}

impl From<&str> for Value {
    fn from(value: &str) -> Self {
        Value::String(value.to_string())
    }
}

impl From<i64> for Value {
    fn from(value: i64) -> Self {
        Value::Integer(value)
    }
}

impl From<Vec<String>> for Value {
    fn from(value: Vec<String>) -> Self {
        Value::List(value)
    }
}

impl From<Vec<&str>> for Value {
    fn from(value: Vec<&str>) -> Self {
        Value::List(value.into_iter().map(|v| v.to_string()).collect())
    }
}

struct Entry {
    value: Value,
    expires_at: Option<Instant>,
}

impl Entry {
    fn is_expired(&self) -> bool {
        match self.expires_at {
            Some(deadline) => Instant::now() > deadline,
            None => false,
        }
    }

    fn ttl(&self) -> Result {
        match self.expires_at {
            Some(deadline) => Result::Ttl(Ttl::Seconds(
                deadline
                    .saturating_duration_since(Instant::now())
                    .as_secs_f64(),
            )),
            None => Result::Ttl(Ttl::Persistent),
        }
    }
}

struct Redis {
    db: HashMap<String, Entry>,
}

impl Redis {
    fn new() -> Self {
        Redis { db: HashMap::new() }
    }
    fn delete_expired(&mut self) {
        self.db.retain(|_, entry| !entry.is_expired());
    }

    fn set<T: Into<Value>>(&mut self, key: &str, value: T, expires_in: Option<f64>) -> bool {
        self.delete_expired();
        self.db
            .insert(
                key.to_string(),
                Entry {
                    value: value.into(),
                    expires_at: expires_in.map(|s| Instant::now() + Duration::from_secs_f64(s)),
                },
            )
            .is_none()
    }

    fn get(&self, key: &str) -> Option<&Entry> {
        self.db.get(key).filter(|entry| !entry.is_expired())
    }

    fn get_all(&self) -> Vec<(&str, &Entry)> {
        self.db
            .iter()
            .filter(|(_, entry)| !entry.is_expired())
            .map(|(key, entry)| (key.as_str(), entry))
            .collect()
    }

    fn del(&mut self, key: &str) -> bool {
        self.delete_expired();
        self.db.remove(key).is_some()
    }

    fn len(&self) -> usize {
        self.db.values().filter(|entry| !entry.is_expired()).count()
    }

    fn set_expire(&mut self, key: &str, expire_in: f64) -> bool {
        self.delete_expired();
        self.db
            .get_mut(key)
            .map(|entry| {
                entry.expires_at = Some(Instant::now() + Duration::from_secs_f64(expire_in))
            })
            .is_some()
    }

    fn ttl(&self, key: &str) -> Result {
        self.db
            .get(key)
            .map(|entry| entry.ttl())
            .unwrap_or(Result::Ttl(Ttl::Missing))
    }

    fn incr(&mut self, key: &str) -> Result {
        self.delete_expired();
        self.db
            .get_mut(key)
            .map(|entry| match &mut entry.value {
                Value::Integer(value) => {
                    *value += 1;
                    Result::Ok
                }
                _ => Result::NotInteger,
            })
            .unwrap_or(Result::Missing)
    }

    fn lpush(&mut self, key: &str, new_value: &str) -> Result {
        self.delete_expired();
        self.db
            .get_mut(key)
            .map(|entry| match &mut entry.value {
                Value::List(value) => {
                    value.insert(0, new_value.to_string());
                    Result::Ok
                }
                _ => Result::NotList,
            })
            .unwrap_or(Result::Missing)
    }
}

fn print_redis(redis: &Redis, key: &str) {
    match redis.get(key) {
        Some(entry) => match &entry.value {
            Value::String(value) => {
                println!("{} | expires in: {}", value, entry.ttl());
            }
            Value::Integer(value) => {
                println!("{} | expires in: {}", value, entry.ttl());
            }
            Value::List(value) => {
                println!("{:?} | expires in: {}", value, entry.ttl());
            }
        },
        None => println!("Key doesn't exist"),
    }
}

fn print_all_redis(redis: &Redis) {
    println!("All Records:");
    for (key, entry) in redis.get_all() {
        match &entry.value {
            Value::String(value) => {
                println!("{}: {} | expires in: {}", key, value, entry.ttl());
            }
            Value::Integer(value) => {
                println!("{}: {} | expires in: {}", key, value, entry.ttl());
            }
            Value::List(value) => {
                println!("{}: {:?} | expires in: {}", key, value, entry.ttl());
            }
        }
    }
}

fn main() {
    let mut redis: Redis = Redis::new();
    redis.set("name", "Razvan", None);
    redis.set("varsta", 18, None);

    print_redis(&redis, "name");

    redis.del("name");
    redis.set("cine", "Razvan", Some(2.0));

    thread::sleep(Duration::from_millis(500));
    print_all_redis(&redis);

    redis.set_expire("cine", 1.7);
    print_all_redis(&redis);

    println!("ttl: {}", redis.ttl("cine"));

    thread::sleep(Duration::from_millis(2000));
    print_all_redis(&redis);

    redis.set("map", vec!["Salut", "Sunt", "Razvan"], None);
    print_all_redis(&redis);

    redis.incr("varsta");
    redis.lpush("map", "Salut2");

    print_all_redis(&redis);

    println!("{}", redis.len());
}
