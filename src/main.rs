
mod net;
use net::discovery::{listner, ping};
use std::thread;
use std::time::{SystemTime, UNIX_EPOCH};

fn main(){
    let username = std::env::args().nth(1).unwrap_or_else(|| "anon".to_string());
    let nanos = SystemTime::now().duration_since(UNIX_EPOCH).unwrap().as_nanos();
    let id = format!("{}-{}", std::process::id(), nanos);

    let listener_id = id.clone();
    let l = thread::spawn(move || listner(listener_id));
    let a = thread::spawn(move || ping(id, username, 7878));

    l.join().unwrap();
    a.join().unwrap();
}