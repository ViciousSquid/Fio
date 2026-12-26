//! The port opened at the home router (UPnP), for friends to come in by, and
//! closed again. Asked for only while hosting over the Internet. A router
//! that does not answer or will not is no error: friends are then let in one
//! at a time, by their own code.

use std::io::{Read, Write};
use std::net::{Ipv4Addr, SocketAddrV4, TcpStream, ToSocketAddrs, UdpSocket};
use std::time::{Duration, Instant};

const ROUTERS: SocketAddrV4 = SocketAddrV4::new(Ipv4Addr::new(239, 255, 255, 250), 1900);
/// What a router may call the service, all it says of it being the same.
const SERVICES: [&str; 3] = [
    "WANIPConnection:2",
    "WANIPConnection:1",
    "WANPPPConnection:1",
];
const ANSWERS_IN: Duration = Duration::from_millis(1500);
const PATIENCE: Duration = Duration::from_secs(3);
/// Seconds, for a crash to leave nothing open for long.
const LEASE: u32 = 4 * 3600;
const MOST: u64 = 256 * 1024;

/// An open port; [`Opened::close`] closes it.
#[derive(Clone, Debug, PartialEq)]
pub struct Opened {
    control: Url,
    service: String,
    port: u16,
    /// The address the router has itself, if it says.
    pub outside: Option<Ipv4Addr>,
}

#[derive(Clone, Debug, PartialEq)]
struct Url {
    host: String,
    port: u16,
    path: String,
}

impl Url {
    fn read(text: &str) -> Option<Url> {
        let rest = text.trim().strip_prefix("http://")?;
        let (at, path) = rest.split_at(rest.find('/').unwrap_or(rest.len()));
        let (host, port) = match at.split_once(':') {
            Some((h, p)) => (h, p.parse().ok()?),
            None => (at, 80),
        };
        let path = if path.is_empty() { "/" } else { path };
        let clean = |s: &str| !s.contains(|c: char| c.is_control() || c == ' ');
        (!host.is_empty() && clean(text.trim())).then(|| Url {
            host: host.into(),
            port,
            path: path.into(),
        })
    }

    /// Another place of the same router: its own, or a whole address.
    fn to(&self, place: &str) -> Option<Url> {
        if place.starts_with("http://") {
            return Url::read(place).filter(|u| u.host == self.host);
        }
        let path = format!("/{}", place.trim_start_matches('/'));
        Url::read(&format!("http://{}:{}{path}", self.host, self.port))
    }

    fn ask(&self, method: &str, extra: &str, body: &str) -> Option<String> {
        let at = (self.host.as_str(), self.port)
            .to_socket_addrs()
            .ok()?
            .find(|a| a.is_ipv4())?;
        // (A router is of one's own network: nobody else is asked for a way in.)
        if !crate::code::at_home(at.ip()) {
            return None;
        }
        let mut s = TcpStream::connect_timeout(&at, PATIENCE).ok()?;
        s.set_read_timeout(Some(PATIENCE)).ok()?;
        s.set_write_timeout(Some(PATIENCE)).ok()?;
        let Url { host, port, path } = self;
        let n = body.len();
        write!(s, "{method} {path} HTTP/1.0\r\nHost: {host}:{port}\r\nConnection: close\r\nContent-Length: {n}\r\n{extra}\r\n{body}").ok()?;
        let mut bytes = Vec::new();
        // (Some routers cut the line when they are done.)
        let _ = s.take(MOST).read_to_end(&mut bytes);
        let text = String::from_utf8_lossy(&bytes).into_owned();
        let ok = text.split_whitespace().nth(1) == Some("200");
        ok.then(|| {
            text.split_once("\r\n\r\n")
                .map_or(String::new(), |t| t.1.into())
        })
    }
}

/// What is between `<tag>` and its end, in `text`.
fn within<'a>(text: &'a str, tag: &str) -> Option<&'a str> {
    let from = text.find(&format!("<{tag}>"))? + tag.len() + 2;
    Some(text[from..].split_once("</")?.0.trim())
}

/// Where a router's description says its way out is ruled, and its name.
fn control(description: &str) -> Option<(String, String)> {
    description.split("<service>").skip(1).find_map(|s| {
        let kind = within(s, "serviceType")?;
        let known = SERVICES.iter().any(|k| {
            kind.strip_suffix(k)
                .is_some_and(|p| p.ends_with("service:"))
        });
        known.then(|| Some((within(s, "controlURL")?.to_string(), kind.to_string())))?
    })
}

fn call(control: &Url, service: &str, action: &str, what: &[(&str, String)]) -> Option<String> {
    let args: String = what
        .iter()
        .map(|(k, v)| format!("<{k}>{v}</{k}>"))
        .collect();
    let body = format!(
        "<?xml version=\"1.0\"?><s:Envelope xmlns:s=\"http://schemas.xmlsoap.org/soap/envelope/\" \
         s:encodingStyle=\"http://schemas.xmlsoap.org/soap/encoding/\"><s:Body><u:{action} \
         xmlns:u=\"{service}\">{args}</u:{action}></s:Body></s:Envelope>"
    );
    let extra = format!(
        "Content-Type: text/xml; charset=\"utf-8\"\r\nSOAPAction: \"{service}#{action}\"\r\n"
    );
    control.ask("POST", &extra, &body)
}

/// The descriptions of the routers that answer.
fn routers() -> Vec<Url> {
    let mut found = Vec::new();
    let Ok(socket) = UdpSocket::bind("0.0.0.0:0") else {
        return found;
    };
    let ask =
        "M-SEARCH * HTTP/1.1\r\nHOST: 239.255.255.250:1900\r\nMAN: \"ssdp:discover\"\r\nMX: 1\r\n\
               ST: urn:schemas-upnp-org:device:InternetGatewayDevice:1\r\n\r\n";
    let _ = socket.send_to(ask.as_bytes(), ROUTERS);
    let (end, mut data) = (Instant::now() + ANSWERS_IN, [0; 4096]);
    while let Some(left) = end
        .checked_duration_since(Instant::now())
        .filter(|l| !l.is_zero())
    {
        let _ = socket.set_read_timeout(Some(left));
        let Ok((n, _)) = socket.recv_from(&mut data) else {
            break;
        };
        let text = String::from_utf8_lossy(&data[..n]).into_owned();
        let place = text.lines().filter_map(|l| l.split_once(':'));
        let url = place
            .filter(|(k, _)| k.trim().eq_ignore_ascii_case("location"))
            .find_map(|(_, v)| Url::read(v));
        found.extend(url.filter(|u| !found.contains(u)));
    }
    found
}

/// Have the router send what comes to `port` here. Waits for the router:
/// not to be called where a frame waits.
pub fn open(port: u16) -> Option<Opened> {
    routers().iter().find_map(|router| open_at(router, port))
}

fn open_at(router: &Url, port: u16) -> Option<Opened> {
    let (place, service) = control(&router.ask("GET", "", "")?)?;
    let control = router.to(&place)?;
    let here = UdpSocket::bind("0.0.0.0:0").ok()?;
    here.connect((control.host.as_str(), control.port)).ok()?;
    let here = here.local_addr().ok()?.ip();
    let what = [
        ("NewRemoteHost", String::new()),
        ("NewExternalPort", port.to_string()),
        ("NewProtocol", "UDP".into()),
        ("NewInternalPort", port.to_string()),
        ("NewInternalClient", here.to_string()),
        ("NewEnabled", "1".into()),
        ("NewPortMappingDescription", "Fio".into()),
        ("NewLeaseDuration", LEASE.to_string()),
    ];
    call(&control, &service, "AddPortMapping", &what)?;
    let outside = call(&control, &service, "GetExternalIPAddress", &[]);
    let outside = outside.and_then(|t| within(&t, "NewExternalIPAddress")?.parse().ok());
    Some(Opened {
        control,
        service,
        port,
        outside,
    })
}

impl Opened {
    pub fn close(&self) {
        let what = [
            ("NewRemoteHost", String::new()),
            ("NewExternalPort", self.port.to_string()),
            ("NewProtocol", "UDP".into()),
        ];
        call(&self.control, &self.service, "DeletePortMapping", &what);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::{BufRead, BufReader};
    use std::net::TcpListener;

    const ABOUT: &str = "<root><service><serviceType>urn:schemas-upnp-org:service:Layer3Forwarding:1</serviceType>\
        <controlURL>/no</controlURL></service><service> <serviceType>urn:schemas-upnp-org:service:WANIPConnection:1\
        </serviceType><controlURL>ctl/IPConn</controlURL></service></root>";

    #[test]
    fn a_port_is_opened_and_closed_at_a_router() {
        let router = TcpListener::bind("127.0.0.1:0").unwrap();
        let url = Url::read(&format!("http://{}/desc.xml", router.local_addr().unwrap())).unwrap();
        let answers = std::thread::spawn(move || {
            let mut asked = Vec::new();
            for answer in [
                ABOUT,
                "",
                "<a><NewExternalIPAddress>203.0.113.9</NewExternalIPAddress></a>",
                "",
            ] {
                let mut r = BufReader::new(router.accept().unwrap().0);
                let (mut head, mut n) = (String::new(), 0);
                while !head.ends_with("\r\n\r\n") {
                    let mut line = String::new();
                    r.read_line(&mut line).unwrap();
                    n = line
                        .strip_prefix("Content-Length: ")
                        .map_or(n, |v| v.trim().parse().unwrap());
                    head += &line;
                }
                let mut body = vec![0; n];
                r.read_exact(&mut body).unwrap();
                write!(r.get_mut(), "HTTP/1.1 200 OK\r\n\r\n{answer}").unwrap();
                asked.push(head + &String::from_utf8(body).unwrap());
            }
            asked
        });
        let opened = open_at(&url, 39750).unwrap();
        assert_eq!(opened.outside, Some(Ipv4Addr::new(203, 0, 113, 9)));
        opened.close();
        let asked = answers.join().unwrap();
        assert!(asked[0].starts_with("GET /desc.xml "));
        assert!(
            asked[1].starts_with("POST /ctl/IPConn ") && asked[1].contains("#AddPortMapping\"")
        );
        assert!(
            asked[1].contains("<NewInternalClient>127.0.0.1<")
                && asked[1].contains("<NewExternalPort>39750<")
        );
        assert!(
            asked[3].contains("<u:DeletePortMapping")
                && asked[3].contains("<NewExternalPort>39750<")
        );
    }

    #[test]
    fn a_router_s_word_leads_nowhere_else() {
        let router = Url::read("http://192.168.1.1:5000/a").unwrap();
        assert_eq!(router.to("x/y").unwrap(), router.to("/x/y").unwrap());
        assert_eq!(router.to("http://192.168.1.1:80/z").unwrap().port, 80);
        assert_eq!(router.to("http://203.0.113.9/z"), None);
        assert_eq!(router.to("a b\r\nX: y"), None);
        assert_eq!(Url::read("https://192.168.1.1/"), None);
        assert_eq!(
            Url::read("http://203.0.113.9:9/")
                .unwrap()
                .ask("GET", "", ""),
            None
        );
        assert_eq!(
            control("<service><serviceType>x</serviceType></service>"),
            None
        );
    }
}
