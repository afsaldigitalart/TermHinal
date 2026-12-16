use std::net::UdpSocket;
use std::time::Duration;
use std::thread;

const PORT: u16 = 8015;

pub fn listner(my_id: String) {
    let socket = UdpSocket::bind(("0.0.0.0", PORT)).expect("Binding Failed");
    let mut buf = [0u8; 512];

    loop {
        let (len, src) = match socket.recv_from(&mut buf){
            Ok(v) => v,
            Err(e) => {
                eprintln!("Error: {e}");
                continue;
            }
        };

        let Ok(text) = std::str::from_utf8(&buf[..len]) else{
            continue;
        };

        let parts: Vec<&str> = text.split('|').collect();
    
        if parts.len()!=3{continue;}

        if parts[0] == my_id {continue;}

        let tcp_port: u16 = match parts[2].parse(){
            Ok(p) => p,
            Err(e) => continue
        };

    }
}


pub fn ping(id: String, username: String, tcp_port: u16){

    let socket = UdpSocket::bind("0.0.0.0:7878").expect("Binding Failed");
    socket.set_broadcast(true).expect("Broadcast failed");

    let message = format!("{id}|{username}|{tcp_port}");
    let target = format!("255.255.255.255:{PORT}");

    loop{
        if let Err(e) = socket.send_to(message.as_bytes(), &target){
            eprintln!("Error Sending");

        }
        thread::sleep(Duration::from_secs(3));
    }

}

