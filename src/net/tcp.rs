use crate::TCP_PORT;
use std::net::{TcpListener, TcpStream};
use std::io:: {BufRead, BufReader};
use std::thread;



pub fn tcp_listener(){
    let listener = TcpListener::bind(format!("0.0.0.0:{TCP_PORT}"))
        .expect("Failed TCP Binding");

    for stream in listener.incoming(){
        match stream {
            Ok(stream) => {
                thread::spawn(move || client_handle(stream));
            }     
            Err(e)=> eprintln!("[tcp] accept error: {e}"),     
        }
    }
}

pub fn client_handle(stream: TcpStream){
    let Ok(peer_addr) = stream.peer_addr() else { return; };
    let reader = BufReader::new(stream);

    for line in reader.lines(){
        match line{
            Ok (line)=> println!("From {}: {}", peer_addr, line),
            Err(_) => break,
            
        }

    }


}