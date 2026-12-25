//! Finds the page of a TortOS console, to open it in the browser: "Down To The Wire" over the USB
//! cable, "Over The Hare" over Wi-Fi. It is the same server either way.
//!
//! On the cable a console is a network adapter with an address that never changes, and gives the
//! computer one beside it. So the computer having an address in that network means a console is plugged in.

use crate::hare::normalize_host;
use futures_util::{future::join_all, stream, StreamExt};
use serde::Serialize;
use std::net::{IpAddr, Ipv4Addr, UdpSocket};
use std::time::Duration;

/// A console's own address on the cable: Pixel 2, RG353VS and RG ARC-D, then the Brick.
const CABLE: [Ipv4Addr; 2] = [Ipv4Addr::new(10, 42, 0, 1), Ipv4Addr::new(10, 55, 0, 2)];

/// Where a page may be.
#[derive(Debug, Clone)]
pub struct Place {
    pub name: String,
    pub host: String,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Page {
    pub name: String,
    pub url: String,
}

#[derive(Debug, Default, PartialEq, Serialize)]
pub struct Nearby {
    /// A console is on the USB cable, whether or not its page is open.
    pub cable: bool,
    pub pages: Vec<Page>,
}

/// The address this computer would talk to `to` from. Nothing is sent.
fn own_address(to: Ipv4Addr) -> Option<Ipv4Addr> {
    let s = UdpSocket::bind((Ipv4Addr::UNSPECIFIED, 0)).ok()?;
    s.connect((to, 80)).ok()?;
    match s.local_addr().ok()?.ip() {
        IpAddr::V4(ip) => Some(ip),
        IpAddr::V6(_) => None,
    }
}

fn beside(own: Ipv4Addr, console: Ipv4Addr) -> bool {
    own != console && own.octets()[..3] == console.octets()[..3]
}

/// Consoles plugged into this computer.
pub fn on_cable() -> Vec<Place> {
    CABLE
        .into_iter()
        .filter(|&c| own_address(c).is_some_and(|own| beside(own, c)))
        .map(|c| Place { name: "USB".into(), host: c.to_string() })
        .collect()
}

/// Is this a console's address on the cable, with no such console plugged in? Then whatever answers there is something else.
pub fn unplugged(host: &str) -> bool {
    CABLE.iter().any(|c| c.to_string() == host.trim()) && !on_cable().iter().any(|p| p.host == host.trim())
}

/// A console serves the page to anyone, and its files only after the PIN. The Android companion has no page.
async fn is_console(client: &reqwest::Client, base: &str) -> bool {
    let status = |path: &str| client.get(format!("{base}{path}")).send();
    matches!(status("/").await, Ok(r) if r.status().is_success())
        && matches!(status("/api/list?p=roms").await, Ok(r) if r.status() == reqwest::StatusCode::UNAUTHORIZED)
}

/// Without a port in the address, tries those TortOS uses.
async fn page_at(client: &reqwest::Client, place: &Place) -> Option<Page> {
    let base = normalize_host(&place.host);
    let mut urls = vec![base.clone()];
    if !base.split_once("://").is_some_and(|(_, h)| h.contains(':')) {
        urls.extend([8080, 8081].map(|p| format!("{base}:{p}")));
    }
    // All at once, but the first in order wins.
    let tries = urls.into_iter().map(|url| async move { is_console(client, &url).await.then_some(url) });
    let mut tries = std::pin::pin!(stream::iter(tries).buffered(3).filter_map(|u| async { u }));
    let url = tries.next().await?;
    Some(Page { name: place.name.clone(), url })
}

async fn pages_at(client: &reqwest::Client, places: &[Place]) -> Vec<Page> {
    let mut pages: Vec<Page> = vec![];
    for p in join_all(places.iter().map(|p| page_at(client, p))).await.into_iter().flatten() {
        if !pages.iter().any(|x| x.url == p.url) {
            pages.push(p);
        }
    }
    pages
}

fn client() -> Result<reqwest::Client, String> {
    reqwest::Client::builder()
        .no_proxy()
        // Windows takes 2 seconds to find out that nobody listens on a port.
        .timeout(Duration::from_secs(3))
        .build()
        .map_err(|e| e.to_string())
}

pub async fn has_page(base: &str) -> Result<bool, String> {
    Ok(is_console(&client()?, base).await)
}

/// The console on the cable, or else every one with a saved address.
pub async fn find(cable: Vec<Place>, saved: Vec<Place>) -> Result<Nearby, String> {
    let client = client()?;
    let on_cable = !cable.is_empty();
    let mut pages = pages_at(&client, &cable).await;
    if pages.is_empty() {
        pages = pages_at(&client, &saved).await;
    }
    Ok(Nearby { cable: on_cable, pages })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testing::{Console, Kind};

    fn place(name: &str, host: &str) -> Place {
        Place { name: name.into(), host: host.into() }
    }
    fn names(n: &Nearby) -> Vec<&str> {
        n.pages.iter().map(|p| p.name.as_str()).collect()
    }
    /// Nobody listens there.
    fn closed() -> String {
        std::net::TcpListener::bind("127.0.0.1:0").unwrap().local_addr().unwrap().to_string()
    }

    #[test]
    fn knows_the_cable_by_the_address_beside() {
        let console = CABLE[0];
        assert!(beside(Ipv4Addr::new(10, 42, 0, 2), console));
        assert!(!beside(Ipv4Addr::new(192, 168, 1, 7), console), "the way there is through the router");
        assert!(!beside(console, console), "this computer has the address itself");
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn cable_then_saved() {
        let (usb, a, b) = (Console::start(Kind::TortOs), Console::start(Kind::TortOs), Console::start(Kind::TortOs));
        let saved = || vec![place("A", &a.host), place("B", &b.host), place("A again", &a.host), place("Off", &closed())];

        let n = find(vec![place("USB", &usb.host)], saved()).await.unwrap();
        assert_eq!(n, Nearby { cable: true, pages: vec![Page { name: "USB".into(), url: format!("http://{}", usb.host) }] });

        // Plugged in, but only the Wi-Fi ones have the page open.
        let n = find(vec![place("USB", &closed())], saved()).await.unwrap();
        assert_eq!((n.cable, names(&n)), (true, vec!["A", "B"]));
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn skips_what_is_not_a_console_page() {
        let (duo, brick) = (Console::start(Kind::Companion), Console::start(Kind::TortOs));
        let n = find(vec![], vec![place("Duo", &duo.host), place("Off", &closed())]).await.unwrap();
        assert_eq!(n, Nearby::default());
        assert!(!has_page(&format!("http://{}", duo.host)).await.unwrap());
        assert!(has_page(&format!("http://{}", brick.host)).await.unwrap());
    }
}
