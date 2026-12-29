//! A DNS resolver over the platform's `getaddrinfo` (`ToSocketAddrs`).
//!
//! iroh's default resolver reads `/etc/resolv.conf`, which ESP-IDF does not
//! have; lwIP's `getaddrinfo` uses the DNS server DHCP handed out. Adapted
//! from n0's iroh-esp32-examples (`std_dns_resolver.rs`). A and AAAA only:
//! no TXT records, so no DNS address lookup (the ticket carries the relay
//! and the direct addresses).

use std::net::{IpAddr, Ipv4Addr, Ipv6Addr, ToSocketAddrs};

use jonggrang_sdk::iroh::dns::{BoxIter, DnsError, DnsResolver, Resolver, TxtRecordData};
use n0_error::e;
use n0_future::boxed::BoxFuture;

/// The resolver, for [`jonggrang_sdk::Client::with_dns_resolver`].
pub fn resolver() -> DnsResolver {
    DnsResolver::custom(GetAddrInfo)
}

#[derive(Debug, Clone)]
struct GetAddrInfo;

/// Resolves `host` with `getaddrinfo` off the async runtime.
async fn lookup(host: String) -> Result<Vec<IpAddr>, DnsError> {
    let h = host.strip_suffix('.').unwrap_or(&host).to_string();
    let addrs = tokio::task::spawn_blocking(move || (h.as_str(), 0).to_socket_addrs())
        .await
        .map_err(|_| e!(DnsError::NoResponse))?
        .map_err(|err| {
            log::debug!("getaddrinfo {host}: {err}");
            e!(DnsError::NoResponse)
        })?;
    Ok(addrs.map(|a| a.ip()).collect())
}

impl Resolver for GetAddrInfo {
    fn lookup_ipv4(&self, host: String) -> BoxFuture<Result<BoxIter<Ipv4Addr>, DnsError>> {
        Box::pin(async move {
            let v4: Vec<Ipv4Addr> = lookup(host)
                .await?
                .into_iter()
                .filter_map(|ip| match ip {
                    IpAddr::V4(ip) => Some(ip),
                    IpAddr::V6(_) => None,
                })
                .collect();
            if v4.is_empty() {
                return Err(e!(DnsError::NoResponse));
            }
            Ok(Box::new(v4.into_iter()) as BoxIter<Ipv4Addr>)
        })
    }

    fn lookup_ipv6(&self, host: String) -> BoxFuture<Result<BoxIter<Ipv6Addr>, DnsError>> {
        Box::pin(async move {
            let v6: Vec<Ipv6Addr> = lookup(host)
                .await?
                .into_iter()
                .filter_map(|ip| match ip {
                    IpAddr::V6(ip) => Some(ip),
                    IpAddr::V4(_) => None,
                })
                .collect();
            if v6.is_empty() {
                return Err(e!(DnsError::NoResponse));
            }
            Ok(Box::new(v6.into_iter()) as BoxIter<Ipv6Addr>)
        })
    }

    fn lookup_txt(&self, _host: String) -> BoxFuture<Result<BoxIter<TxtRecordData>, DnsError>> {
        Box::pin(async { Err(e!(DnsError::NoResponse)) })
    }

    fn clear_cache(&self) {}

    fn reset(&self) -> Box<dyn Resolver> {
        Box::new(self.clone())
    }
}
