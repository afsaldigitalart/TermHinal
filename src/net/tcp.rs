use crate::TCP_PORT;
use crate::net::discovery::PeerTable;
use std::net::{TcpListener, TcpStream, IpAddr};
use std::io:: {self, BufRead, BufReader, Write};
use std::thread;


pub fn tcp_listener(table: PeerTable){
    let listener = TcpListener::bind(format!("0.0.0.0:{TCP_PORT}"))
        .expect("Failed TCP Binding");

    for stream in listener.incoming(){
        match stream {

            Ok(stream) => {
                let p_table = table.clone();
                thread::spawn(move || client_handle(stream, p_table));
            }     
            Err(e)=> eprintln!("[tcp] accept error: {e}"),     
        }
    }
}

pub fn client_handle(stream: TcpStream, table: PeerTable){

    let Ok(peer_addr) = stream.peer_addr() else { return; };
    let name: String = table    
        .lock()
        .unwrap()
        .values()
        .find(|p| p.ip == peer_addr.ip())
        .map(|p|p.username.clone())
        .unwrap_or_else(|| peer_addr.ip().to_string());

    let reader = BufReader::new(stream);

    for line in reader.lines(){
        match line{
            Ok(line) => {
                print!("\r\x1b[2K{name}: {line}\n> ");
                io::stdout().flush().unwrap();
            }
            Err(_) => break,

        }

    }
}

pub fn send_message(ip: IpAddr, text: &str) -> std::io::Result<()> {
    let mut stream = TcpStream::connect((ip, TCP_PORT))?;
    writeln!(stream, "{text}")?;
    Ok(())
}