use socket2::{Domain, Protocol, Socket, Type};
use std::io::{Read, Write};
use std::net::{IpAddr, Ipv4Addr, SocketAddr, TcpStream, ToSocketAddrs, UdpSocket};
use std::time::Duration;

const DNS_SERVERS: [Ipv4Addr; 2] = [Ipv4Addr::new(223, 5, 5, 5), Ipv4Addr::new(119, 29, 29, 29)];

#[derive(Debug)]
pub struct DirectResponse {
    pub remote_ip: Ipv4Addr,
    pub status: Option<u32>,
    pub headers: String,
    pub online: bool,
    pub reason: String,
}

#[derive(Debug)]
struct Target {
    host: String,
    port: u16,
    path: String,
    https: bool,
}

pub fn clash_fake_ip(url: &str) -> Option<Ipv4Addr> {
    let target = parse_target(url).ok()?;
    let addrs = (target.host.as_str(), target.port).to_socket_addrs().ok()?;
    addrs.into_iter().find_map(|address| match address.ip() {
        IpAddr::V4(ip) if is_fake_ip(ip) => Some(ip),
        _ => None,
    })
}

fn is_fake_ip(ip: Ipv4Addr) -> bool {
    let octets = ip.octets();
    octets[0] == 198 && (octets[1] == 18 || octets[1] == 19)
}

pub fn probe(url: &str, local_ip: &str, timeout_ms: u64) -> Result<DirectResponse, String> {
    let target = parse_target(url)?;
    let local_ip: Ipv4Addr = local_ip
        .parse()
        .map_err(|error| format!("直连探测的本地IP无效({local_ip}): {error}"))?;
    if local_ip.is_unspecified() || local_ip.is_loopback() && !is_loopback_host(&target.host) {
        return Err(format!("直连探测拒绝使用本地IP {local_ip}"));
    }

    let real_ips = if let Ok(ip) = target.host.parse::<Ipv4Addr>() {
        vec![ip]
    } else {
        resolve_direct(&target.host, local_ip, timeout_ms)?
    };
    if real_ips.is_empty() {
        return Err(format!("直连DNS未返回IPv4: {}", target.host));
    }

    let timeout = Duration::from_millis(timeout_ms.clamp(200, 15_000));
    let mut failures = Vec::new();
    for remote_ip in real_ips {
        match connect_bound(local_ip, remote_ip, target.port, timeout) {
            Ok(mut stream) => {
                if target.https {
                    return Ok(DirectResponse {
                        remote_ip,
                        status: None,
                        headers: String::new(),
                        online: true,
                        reason: "HTTPS端口TCP握手成功".into(),
                    });
                }
                let request = format!(
                    "HEAD {} HTTP/1.1\r\nHost: {}\r\nUser-Agent: python-requests/2.34.2\r\nAccept-Encoding: gzip, deflate\r\nAccept: */*\r\nConnection: close\r\n\r\n",
                    target.path,
                    host_header(&target)
                );
                if let Err(error) = stream.write_all(request.as_bytes()) {
                    failures.push(format!("{remote_ip} 发送失败: {error}"));
                    continue;
                }
                let mut response = Vec::new();
                let mut buffer = [0u8; 2048];
                while response.len() < 16 * 1024 {
                    match stream.read(&mut buffer) {
                        Ok(0) => break,
                        Ok(count) => {
                            response.extend_from_slice(&buffer[..count]);
                            if response.windows(4).any(|part| part == b"\r\n\r\n") {
                                break;
                            }
                        }
                        Err(error) => {
                            failures.push(format!("{remote_ip} 读取失败: {error}"));
                            break;
                        }
                    }
                }
                if response.is_empty() {
                    continue;
                }
                return classify_http(remote_ip, &target, &response);
            }
            Err(error) => failures.push(format!(
                "{remote_ip}:{port} 连接失败: {error}",
                port = target.port
            )),
        }
    }
    Err(format!("校园网出口直连失败: {}", failures.join(" | ")))
}

fn connect_bound(
    local_ip: Ipv4Addr,
    remote_ip: Ipv4Addr,
    port: u16,
    timeout: Duration,
) -> Result<TcpStream, String> {
    let socket = Socket::new(Domain::IPV4, Type::STREAM, Some(Protocol::TCP))
        .map_err(|error| format!("创建直连Socket失败: {error}"))?;
    let bind_address = SocketAddr::new(IpAddr::V4(local_ip), 0);
    socket
        .bind(&bind_address.into())
        .map_err(|error| format!("绑定校园网IP {local_ip} 失败: {error}"))?;
    let remote = SocketAddr::new(IpAddr::V4(remote_ip), port);
    socket
        .connect_timeout(&remote.into(), timeout)
        .map_err(|error| error.to_string())?;
    socket
        .set_read_timeout(Some(timeout))
        .map_err(|error| format!("设置读取超时失败: {error}"))?;
    socket
        .set_write_timeout(Some(timeout))
        .map_err(|error| format!("设置发送超时失败: {error}"))?;
    Ok(socket.into())
}

fn classify_http(
    remote_ip: Ipv4Addr,
    target: &Target,
    response: &[u8],
) -> Result<DirectResponse, String> {
    let text = String::from_utf8_lossy(response);
    let header_end = text.find("\r\n\r\n").unwrap_or(text.len());
    let headers = text[..header_end].to_string();
    let status = headers
        .lines()
        .next()
        .and_then(|line| line.split_whitespace().nth(1))
        .and_then(|value| value.parse::<u32>().ok());
    let Some(status) = status else {
        return Err(format!(
            "直连响应不是有效HTTP: {}",
            headers.chars().take(160).collect::<String>()
        ));
    };
    let lower = headers.to_ascii_lowercase();
    let baidu = target.host.eq_ignore_ascii_case("www.baidu.com")
        || target.host.to_ascii_lowercase().ends_with(".baidu.com");
    let (online, reason) = if !(200..300).contains(&status) {
        (false, format!("HTTP {status}"))
    } else if lower.contains("\r\nlocation:") {
        (false, format!("HTTP {status} 带跳转"))
    } else if baidu && !lower.contains("\r\nserver: bfe") {
        (
            false,
            format!("HTTP {status} 缺少百度 BFE 响应头，疑似校园门户劫持"),
        )
    } else {
        (true, format!("HTTP {status}"))
    };
    Ok(DirectResponse {
        remote_ip,
        status: Some(status),
        headers,
        online,
        reason,
    })
}

fn host_header(target: &Target) -> String {
    let default_port = if target.https { 443 } else { 80 };
    if target.port == default_port {
        target.host.clone()
    } else {
        format!("{}:{}", target.host, target.port)
    }
}

fn is_loopback_host(host: &str) -> bool {
    host.eq_ignore_ascii_case("localhost")
        || host
            .parse::<Ipv4Addr>()
            .is_ok_and(|address| address.is_loopback())
}

fn parse_target(url: &str) -> Result<Target, String> {
    let (scheme, rest) = url
        .split_once("://")
        .ok_or_else(|| format!("直连探测URL缺少协议: {url}"))?;
    let https = match scheme.to_ascii_lowercase().as_str() {
        "http" => false,
        "https" => true,
        other => return Err(format!("直连探测不支持协议 {other}")),
    };
    let authority_end = rest.find(['/', '?', '#']).unwrap_or(rest.len());
    let authority = &rest[..authority_end];
    let authority = authority.rsplit('@').next().unwrap_or(authority);
    if authority.starts_with('[') {
        return Err("直连探测暂不支持IPv6 URL".into());
    }
    let (host, port) = authority
        .rsplit_once(':')
        .map(|(host, port)| {
            port.parse::<u16>()
                .map(|port| (host.to_string(), port))
                .map_err(|_| format!("直连探测URL端口无效: {url}"))
        })
        .unwrap_or_else(|| Ok((authority.to_string(), if https { 443 } else { 80 })))?;
    if host.is_empty() {
        return Err(format!("直连探测URL缺少主机: {url}"));
    }
    let mut path = if authority_end < rest.len() {
        rest[authority_end..].to_string()
    } else {
        "/".into()
    };
    if path.starts_with('?') {
        path.insert(0, '/');
    }
    if let Some(hash) = path.find('#') {
        path.truncate(hash);
    }
    Ok(Target {
        host,
        port,
        path,
        https,
    })
}

fn resolve_direct(
    host: &str,
    local_ip: Ipv4Addr,
    timeout_ms: u64,
) -> Result<Vec<Ipv4Addr>, String> {
    let query = build_dns_query(host)?;
    let timeout = Duration::from_millis(timeout_ms.clamp(200, 3000));
    let socket = UdpSocket::bind(SocketAddr::new(IpAddr::V4(local_ip), 0))
        .map_err(|error| format!("绑定直连DNS Socket失败: {error}"))?;
    socket
        .set_read_timeout(Some(timeout))
        .map_err(|error| format!("设置直连DNS超时失败: {error}"))?;
    let mut failures = Vec::new();
    for server in DNS_SERVERS {
        if let Err(error) = socket.send_to(&query, SocketAddr::new(IpAddr::V4(server), 53)) {
            failures.push(format!("{server} 发送失败: {error}"));
            continue;
        }
        let mut response = [0u8; 2048];
        match socket.recv_from(&mut response) {
            Ok((length, _)) => match parse_dns_a(&response[..length]) {
                Ok(addresses) if !addresses.is_empty() => return Ok(addresses),
                Ok(_) => failures.push(format!("{server} 没有A记录")),
                Err(error) => failures.push(format!("{server} 响应解析失败: {error}")),
            },
            Err(error) => failures.push(format!("{server} 接收失败: {error}")),
        }
    }
    Err(format!("直连DNS失败({host}): {}", failures.join(" | ")))
}

fn build_dns_query(host: &str) -> Result<Vec<u8>, String> {
    if host.len() > 253 {
        return Err("DNS主机名过长".into());
    }
    let mut packet = vec![
        0x43, 0x4e, 0x01, 0x00, 0x00, 0x01, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
    ];
    for label in host.trim_end_matches('.').split('.') {
        if label.is_empty() || label.len() > 63 {
            return Err(format!("DNS主机名标签无效: {host}"));
        }
        packet.push(label.len() as u8);
        packet.extend_from_slice(label.as_bytes());
    }
    packet.extend_from_slice(&[0, 0, 1, 0, 1]);
    Ok(packet)
}

fn parse_dns_a(packet: &[u8]) -> Result<Vec<Ipv4Addr>, String> {
    if packet.len() < 12 || packet[0] != 0x43 || packet[1] != 0x4e {
        return Err("事务ID不匹配".into());
    }
    if packet[3] & 0x0f != 0 {
        return Err(format!("DNS错误码 {}", packet[3] & 0x0f));
    }
    let questions = u16::from_be_bytes([packet[4], packet[5]]) as usize;
    let answers = u16::from_be_bytes([packet[6], packet[7]]) as usize;
    let mut position = 12usize;
    for _ in 0..questions {
        skip_name(packet, &mut position)?;
        position = position
            .checked_add(4)
            .filter(|end| *end <= packet.len())
            .ok_or("DNS问题段截断")?;
    }
    let mut addresses = Vec::new();
    for _ in 0..answers {
        skip_name(packet, &mut position)?;
        if position + 10 > packet.len() {
            return Err("DNS回答段截断".into());
        }
        let record_type = u16::from_be_bytes([packet[position], packet[position + 1]]);
        let length = u16::from_be_bytes([packet[position + 8], packet[position + 9]]) as usize;
        position += 10;
        if position + length > packet.len() {
            return Err("DNS记录长度越界".into());
        }
        if record_type == 1 && length == 4 {
            addresses.push(Ipv4Addr::new(
                packet[position],
                packet[position + 1],
                packet[position + 2],
                packet[position + 3],
            ));
        }
        position += length;
    }
    Ok(addresses)
}

fn skip_name(packet: &[u8], position: &mut usize) -> Result<(), String> {
    let mut cursor = *position;
    let mut labels = 0;
    loop {
        let length = *packet.get(cursor).ok_or("DNS名称截断")?;
        if length == 0 {
            *position = cursor + 1;
            return Ok(());
        }
        if length & 0xc0 == 0xc0 {
            if cursor + 1 >= packet.len() {
                return Err("DNS压缩指针截断".into());
            }
            *position = cursor + 2;
            return Ok(());
        }
        if length > 63 {
            return Err("DNS标签长度无效".into());
        }
        cursor = cursor
            .checked_add(length as usize + 1)
            .filter(|end| *end <= packet.len())
            .ok_or("DNS标签越界")?;
        labels += 1;
        if labels > 128 {
            return Err("DNS名称标签过多".into());
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::net::TcpListener;
    use std::thread;

    #[test]
    fn recognizes_clash_fake_ip_range() {
        assert!(is_fake_ip(Ipv4Addr::new(198, 18, 0, 53)));
        assert!(is_fake_ip(Ipv4Addr::new(198, 19, 1, 2)));
        assert!(!is_fake_ip(Ipv4Addr::new(110, 242, 2, 3)));
    }

    #[test]
    fn direct_probe_checks_http_status() {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        let server = thread::spawn(move || {
            for status in ["200 OK", "503 Service Unavailable"] {
                let (mut stream, _) = listener.accept().unwrap();
                let mut request = [0u8; 1024];
                let _ = stream.read(&mut request);
                let response = format!(
                    "HTTP/1.1 {status}\r\nContent-Type: text/plain\r\nContent-Length: 0\r\nConnection: close\r\n\r\n"
                );
                stream.write_all(response.as_bytes()).unwrap();
            }
        });
        let url = format!("http://127.0.0.1:{port}/probe");
        let first = probe(&url, "127.0.0.1", 1000).unwrap();
        assert!(first.online);
        let second = probe(&url, "127.0.0.1", 1000).unwrap();
        assert!(!second.online);
        server.join().unwrap();
    }
}
