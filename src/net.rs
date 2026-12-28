//! Measures ping, jitter and packet loss, and shows on which side of the router they start.
use std::{
    net::{IpAddr, ToSocketAddrs},
    time::{Duration, Instant},
};
use windows::Win32::{
    Foundation::HANDLE,
    NetworkManagement::IpHelper::{GetBestRoute, ICMP_ECHO_REPLY, IcmpCloseHandle, IcmpCreateFile, IcmpSendEcho, MIB_IPFORWARDROW},
};

/// Epic's public ping servers, one per matchmaking region.
const REGIONS: &[(&str, &str)] = &[
    ("Europe", "eu"), ("NA East", "nae"), ("NA Central", "nac"), ("NA West", "naw"),
    ("Brazil", "br"), ("Asia", "asia"), ("Oceania", "oce"), ("Middle East", "me"),
];
const PINGS: usize = 100;
const TIMEOUT_MS: u32 = 1000;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Quality {
    pub loss: f32,
    pub ping: f32,
    /// Average change from one ping to the next.
    pub jitter: f32,
    pub worst: f32,
}

impl Quality {
    fn of(pings: &[Option<f32>]) -> Option<Self> {
        let got: Vec<f32> = pings.iter().flatten().copied().collect();
        if got.is_empty() {
            return None;
        }
        let steps: f32 = got.windows(2).map(|w| (w[1] - w[0]).abs()).sum();
        Some(Self {
            loss: 100.0 * (pings.len() - got.len()) as f32 / pings.len() as f32,
            ping: got.iter().sum::<f32>() / got.len() as f32,
            jitter: steps / (got.len() - 1).max(1) as f32,
            worst: got.iter().copied().fold(0.0, f32::max),
        })
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Report {
    /// `None` when the router ignores pings.
    pub router: Option<Quality>,
    pub region: &'static str,
    pub server: Quality,
}

impl Report {
    /// What the numbers mean and what to do.
    pub fn advice(&self) -> &'static str {
        let shaky = |q: &Quality| q.loss >= 1.0 || q.jitter > 8.0;
        match (&self.router, shaky(&self.server)) {
            (Some(r), _) if shaky(r) => {
                "The trouble starts between this PC and your router. Use a network cable, or move closer and switch to 5 GHz Wi-Fi."
            }
            (Some(_), true) => {
                "Your home network is fine. The trouble starts after the router, so restart the router, stop other downloads, then call your provider with these numbers."
            }
            (None, true) => "Packets get lost or delayed on the way. Try a network cable first, then restart the router.",
            (_, false) => "Your connection is clean. No setting can improve it further.",
        }
    }
}

struct Pinger(HANDLE);

impl Pinger {
    fn new() -> Option<Self> {
        unsafe { IcmpCreateFile() }.ok().map(Self)
    }

    /// Round trip in milliseconds.
    fn ping(&self, address: u32) -> Option<f32> {
        const DATA: [u8; 32] = [0; 32];
        // Room for the reply, the echoed data and an ICMP error. u64 keeps it aligned.
        let mut reply = [0u64; (size_of::<ICMP_ECHO_REPLY>() + 64).div_ceil(8)];
        let start = Instant::now();
        let count = unsafe {
            IcmpSendEcho(self.0, address, DATA.as_ptr().cast(), DATA.len() as u16, None, reply.as_mut_ptr().cast(), size_of_val(&reply) as u32, TIMEOUT_MS)
        };
        let time = start.elapsed().as_secs_f32() * 1000.0;
        let status = unsafe { (*reply.as_ptr().cast::<ICMP_ECHO_REPLY>()).Status };
        (count > 0 && status == 0).then_some(time)
    }

    fn many(address: u32) -> Vec<Option<f32>> {
        let Some(pinger) = Self::new() else { return Vec::new() };
        (0..PINGS)
            .map(|_| {
                let result = pinger.ping(address);
                std::thread::sleep(Duration::from_millis(40));
                result
            })
            .collect()
    }
}

impl Drop for Pinger {
    fn drop(&mut self) {
        let _ = unsafe { IcmpCloseHandle(self.0) };
    }
}

/// An IPv4 address in the byte order Windows expects.
fn resolve(region: &str) -> Option<u32> {
    let host = format!("ping-{region}.ds.on.epicgames.com:443");
    host.to_socket_addrs().ok()?.find_map(|a| match a.ip() {
        IpAddr::V4(ip) => Some(u32::from_ne_bytes(ip.octets())),
        IpAddr::V6(_) => None,
    })
}

fn router_towards(address: u32) -> Option<u32> {
    let mut route = MIB_IPFORWARDROW::default();
    let code = unsafe { GetBestRoute(address, None, &mut route) };
    (code == 0 && route.dwForwardNextHop != 0).then_some(route.dwForwardNextHop)
}

/// Finds the closest region, then sends 100 pings to it and to the router at the same time.
pub fn test() -> Result<Report, String> {
    let nearest = std::thread::scope(|s| {
        let tries: Vec<_> = REGIONS
            .iter()
            .map(|(name, code)| s.spawn(move || {
                let address = resolve(code)?;
                let pinger = Pinger::new()?;
                let best = (0..3).filter_map(|_| pinger.ping(address)).fold(f32::MAX, f32::min);
                (best < f32::MAX).then_some((*name, address, best))
            }))
            .collect();
        tries.into_iter().filter_map(|t| t.join().ok().flatten()).min_by(|a, b| a.2.total_cmp(&b.2))
    });
    let (region, address, _) = nearest.ok_or("No Fortnite server answered. Check your internet connection or firewall.")?;
    let (router, server) = std::thread::scope(|s| {
        let router = router_towards(address).map(|r| s.spawn(move || Pinger::many(r)));
        let server = Pinger::many(address);
        (router.and_then(|r| r.join().ok()), server)
    });
    Ok(Report {
        router: router.and_then(|p| Quality::of(&p)),
        region,
        server: Quality::of(&server).ok_or("The Fortnite server stopped answering. Try again.")?,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn quality_counts_loss_and_jitter() {
        let q = Quality::of(&[Some(10.0), None, Some(20.0), Some(12.0)]).unwrap();
        assert_eq!((q.loss, q.ping, q.jitter, q.worst), (25.0, 14.0, 9.0, 20.0));
        assert_eq!(Quality::of(&[Some(5.0)]).unwrap().jitter, 0.0);
        assert!(Quality::of(&[None, None]).is_none() && Quality::of(&[]).is_none());
    }

    #[test]
    fn advice_names_the_side_that_fails() {
        let good = Quality { loss: 0.0, ping: 10.0, jitter: 1.0, worst: 12.0 };
        let bad = Quality { loss: 4.0, ..good };
        let advice = |router, server| Report { router, region: "Europe", server }.advice();
        assert!(advice(Some(good), good).contains("clean"));
        assert!(advice(Some(good), bad).contains("after the router"));
        assert!(advice(Some(bad), bad).contains("between this PC and your router"));
        assert!(advice(None, bad).contains("Packets"));
    }

    #[test]
    fn pings_this_pc() {
        let local = u32::from_ne_bytes([127, 0, 0, 1]);
        assert!(Pinger::new().unwrap().ping(local).unwrap() < 500.0);
    }

    #[test]
    #[ignore]
    fn real_connection() {
        let report = test().unwrap();
        println!("{report:?}\n{}", report.advice());
    }
}
