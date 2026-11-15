use std::net::{TcpListener, TcpStream};
use std::io::{Read, Write};

fn run_net_bench(port: u16, rounds: usize) -> std::io::Result<i64> {
    let addr = format!("127.0.0.1:{}", port);
    let listener = TcpListener::bind(&addr)?;

    let mut client = TcpStream::connect(&addr)?;
    let (mut server, _) = listener.accept()?;

    let mut checksum = 0i64;
    let mut recv_buf = [0u8; 64];

    for i in 0..rounds {
        let ping_msg = format!("PING_{}", i);
        client.write_all(ping_msg.as_bytes())?;
        let recvd1 = server.read(&mut recv_buf)?;

        let pong_msg = format!("PONG_{}", i);
        server.write_all(pong_msg.as_bytes())?;
        let recvd2 = client.read(&mut recv_buf)?;

        checksum += (recvd1 as i64) + (recvd2 as i64);
    }

    Ok(checksum)
}

fn main() {
    let port = 19879;
    let rounds = 5000;
    let chk = run_net_bench(port, rounds).unwrap();
    println!("Net Pingpong Complete: checksum={}", chk);
}
