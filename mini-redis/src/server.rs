use crate::Redis;
use crate::error::DbError;
use std::io::{BufRead, BufReader, Write};
use std::net::{Shutdown, SocketAddr, TcpListener, TcpStream};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, Sender};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::Duration;

fn sweep_loop(redis_mutex_pointer: Arc<Mutex<Redis>>, rx: Receiver<()>) {
    loop {
        match rx.recv_timeout(Duration::from_secs(1)) {
            Ok(()) | Err(RecvTimeoutError::Disconnected) => break,
            Err(RecvTimeoutError::Timeout) => {
                sweep(&redis_mutex_pointer);
            }
        }
    }
}

fn sweep(redis_mutex_pointer: &Arc<Mutex<Redis>>) {
    let mut redis = match redis_mutex_pointer.lock() {
        Ok(redis) => redis,
        Err(poisoned) => {
            eprintln!("Recovering poisoned Redis mutex");
            poisoned.into_inner()
        }
    };
    redis.delete_expired();
}

fn handle_client_stream(
    redis_mutex_pointer: Arc<Mutex<Redis>>,
    stop_redis: Arc<AtomicBool>,
    tx: Sender<()>,
    mut stream: TcpStream,
    addr: SocketAddr,
) -> Result<String, DbError> {
    let mut buffer = String::new();
    let mut stream_reader = BufReader::new(stream.try_clone()?);

    stream
        .write_all(b"Connected to Redis\n> ")
        .map_err(DbError::ConnectionError)?;

    while !stop_redis.load(Ordering::Acquire) {
        match stream_reader.read_line(&mut buffer) {
            Ok(0) => return Ok("Client disconnected".to_string()),
            Ok(n) => {
                println!("Read {} bytes", n);

                let response = match redis_mutex_pointer.lock() {
                    Ok(mut redis) => redis
                        .execute_and_format(&buffer)
                        .unwrap_or_else(|e| format!("{e}\n> ")),
                    Err(_) => "ERR Internal server lock error\n> ".to_string(),
                };

                stream
                    .write_all(response.as_bytes())
                    .map_err(DbError::ConnectionError)?;

                if response.starts_with("Redis shutdown summary:") {
                    stop_redis.store(true, Ordering::Release);
                    let _ = TcpStream::connect(addr);
                    let _ = tx.send(());
                    break;
                }

                buffer.clear();
            }
            Err(e) => return Err(DbError::ConnectionError(e)),
        }
    }

    let _ = stream.shutdown(Shutdown::Both);
    Ok("Stream stopped".to_string())
}

pub fn tcp_server(redis: Redis) -> Result<String, DbError> {
    let listener = TcpListener::bind("127.0.0.1:6767")?;
    let addr = listener.local_addr()?;

    let redis_mutex_instance = Arc::new(Mutex::new(redis));
    let stop_redis_instance = Arc::new(AtomicBool::new(false));

    let (tx, rx) = mpsc::channel();
    let redis_mutex_sweeper = Arc::clone(&redis_mutex_instance);
    let sweeper_handle = thread::spawn(move || sweep_loop(redis_mutex_sweeper, rx));

    for stream in listener.incoming() {
        if stop_redis_instance.load(Ordering::Acquire) {
            break;
        }
        match stream {
            Ok(stream) => {
                let redis_mutex_pointer = Arc::clone(&redis_mutex_instance);
                let stop_redis = Arc::clone(&stop_redis_instance);
                let tx_clone = tx.clone();
                thread::spawn(move || {
                    match handle_client_stream(
                        redis_mutex_pointer,
                        stop_redis,
                        tx_clone,
                        stream,
                        addr,
                    ) {
                        Ok(msg) => println!("{msg}"),
                        Err(err) => eprintln!("Client session error: {err}"),
                    }
                });
            }
            Err(err) => eprintln!("Failed to accept incoming connection: {err}"),
        }
    }

    let _ = tx.send(());
    let _ = sweeper_handle.join();

    Ok("Server stopped".to_string())
}
