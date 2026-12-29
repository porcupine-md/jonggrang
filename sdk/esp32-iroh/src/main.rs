//! ESP32 firmware: a jonggrang client over iroh.
//!
//! On the chip: join Wi-Fi, sync the clock, keep the device key and the
//! pairing in NVS, pair once with `JG_TICKET` + `JG_PAIR_CODE`, then connect
//! to the host over iroh (through its relay, no open port), print
//! `team_status` and stream `events_wait` to the serial console.
//!
//! On a PC (`cargo run --target <host triple>`): the same loop, with the
//! settings from environment variables and a directory instead of NVS.

#[cfg(target_os = "espidf")]
mod esp {
    use esp_idf_svc::eventloop::EspSystemEventLoop;
    use esp_idf_svc::hal::peripherals::Peripherals;
    use esp_idf_svc::nvs::{EspDefaultNvsPartition, EspNvs, NvsDefault};
    use esp_idf_svc::sntp::{EspSntp, SyncStatus};
    use esp_idf_svc::wifi::{
        AuthMethod, BlockingWifi, ClientConfiguration, Configuration, EspWifi,
    };
    use log::{info, warn};

    use esp32_iroh::{Config, Store};

    /// `SSID:PASSWORD`, read at build time (never committed).
    const WIFI_CONFIG: &str = match option_env!("WIFI_CONFIG") {
        Some(v) => v,
        None => "",
    };

    fn build_config() -> Config {
        Config {
            ticket: option_env!("JG_TICKET").map(str::to_string),
            code: option_env!("JG_PAIR_CODE").map(str::to_string),
            device_name: option_env!("JG_DEVICE_NAME")
                .unwrap_or("esp32-iroh")
                .to_string(),
            kinds: option_env!("JG_EVENT_KINDS")
                .unwrap_or("")
                .split(',')
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .map(str::to_string)
                .collect(),
            project: option_env!("JG_PROJECT").map(str::to_string),
        }
    }

    /// The device key and the pairing in NVS namespace `jonggrang`.
    struct Nvs(EspNvs<NvsDefault>);

    impl Store for Nvs {
        fn key(&mut self) -> Option<[u8; 32]> {
            let mut buf = [0u8; 32];
            match self.0.get_blob("key", &mut buf) {
                Ok(Some(b)) if b.len() == 32 => Some(buf),
                _ => None,
            }
        }

        fn set_key(&mut self, key: &[u8; 32]) -> std::io::Result<()> {
            self.0.set_blob("key", key).map_err(std::io::Error::other)
        }

        fn machine(&mut self) -> Option<String> {
            let mut buf = vec![0u8; 2048];
            self.0
                .get_str("machine", &mut buf)
                .ok()
                .flatten()
                .map(str::to_string)
        }

        fn set_machine(&mut self, json: &str) -> std::io::Result<()> {
            self.0
                .set_str("machine", json)
                .map_err(std::io::Error::other)
        }
    }

    fn connect_wifi(
        modem: esp_idf_svc::hal::modem::Modem,
        sys_loop: EspSystemEventLoop,
        nvs: EspDefaultNvsPartition,
    ) -> BlockingWifi<EspWifi<'static>> {
        let (ssid, password) = WIFI_CONFIG
            .split_once(':')
            .expect("build with WIFI_CONFIG='SSID:PASSWORD'");
        let mut wifi = BlockingWifi::wrap(
            EspWifi::new(modem, sys_loop.clone(), Some(nvs)).expect("Wi-Fi driver"),
            sys_loop,
        )
        .expect("Wi-Fi driver");
        wifi.set_configuration(&Configuration::Client(ClientConfiguration {
            ssid: ssid.try_into().expect("SSID too long"),
            password: password.try_into().expect("Wi-Fi password too long"),
            auth_method: if password.is_empty() {
                AuthMethod::None
            } else {
                AuthMethod::WPA2Personal
            },
            ..Default::default()
        }))
        .expect("Wi-Fi configuration");
        wifi.start().expect("Wi-Fi start");
        info!("joining Wi-Fi {ssid}");
        while let Err(e) = wifi.connect() {
            warn!("Wi-Fi connect: {e}; retrying");
            std::thread::sleep(std::time::Duration::from_secs(3));
        }
        wifi.wait_netif_up().expect("Wi-Fi netif up");
        if let Ok(ip) = wifi.wifi().sta_netif().get_ip_info() {
            info!("Wi-Fi up: {}", ip.ip);
        }
        wifi
    }

    /// TLS (the relay) needs the wall clock.
    fn sync_time() -> EspSntp<'static> {
        let sntp = EspSntp::new_default().expect("SNTP");
        for _ in 0..30 {
            if sntp.get_sync_status() == SyncStatus::Completed {
                info!("clock synced");
                return sntp;
            }
            std::thread::sleep(std::time::Duration::from_secs(1));
        }
        warn!("SNTP sync timed out; TLS to the relay may fail");
        sntp
    }

    pub fn main() {
        esp_idf_svc::sys::link_patches();
        esp_idf_svc::log::EspLogger::initialize_default();

        // mio (tokio's I/O driver) needs eventfd.
        let eventfd = esp_idf_svc::sys::esp_vfs_eventfd_config_t {
            max_fds: 5,
            ..Default::default()
        };
        esp_idf_svc::sys::esp!(unsafe { esp_idf_svc::sys::esp_vfs_eventfd_register(&eventfd) })
            .expect("eventfd");

        let peripherals = Peripherals::take().expect("peripherals");
        let sys_loop = EspSystemEventLoop::take().expect("event loop");
        let nvs_part = EspDefaultNvsPartition::take().expect("NVS");
        let mut store =
            Nvs(EspNvs::new(nvs_part.clone(), "jonggrang", true).expect("NVS namespace"));
        let _wifi = connect_wifi(peripherals.modem, sys_loop, nvs_part);
        let _sntp = sync_time();

        let cfg = build_config();
        let key = esp32_iroh::device_key(&mut store).expect("device key in NVS");
        info!("device id {}", key.device_id());
        let client = jonggrang_sdk::Client::new(key)
            .with_dns_resolver(esp32_iroh::dns::resolver())
            .with_client_name("esp32-iroh");

        let rt = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .max_blocking_threads(1)
            .thread_stack_size(8192)
            .build()
            .expect("tokio runtime");
        let mut out = esp32_iroh::print;
        rt.block_on(esp32_iroh::run(&client, &mut store, &cfg, &mut out));
    }
}

#[cfg(target_os = "espidf")]
fn main() {
    esp::main();
}

#[cfg(not(target_os = "espidf"))]
#[tokio::main]
async fn main() {
    use esp32_iroh::{Config, DirStore};
    let _ =
        env_logger::Builder::from_env(env_logger::Env::new().default_filter_or("info")).try_init();
    let var = |k: &str| std::env::var(k).ok().filter(|v| !v.is_empty());
    let cfg = Config {
        ticket: var("JG_TICKET"),
        code: var("JG_PAIR_CODE"),
        device_name: var("JG_DEVICE_NAME").unwrap_or_else(|| "esp32-iroh-host".into()),
        kinds: var("JG_EVENT_KINDS")
            .map(|k| {
                k.split(',')
                    .map(|s| s.trim().to_string())
                    .filter(|s| !s.is_empty())
                    .collect()
            })
            .unwrap_or_default(),
        project: var("JG_PROJECT"),
    };
    let mut store = DirStore(
        var("JG_ESP32_STORE")
            .unwrap_or_else(|| "esp32-iroh-store".into())
            .into(),
    );
    let key = match esp32_iroh::device_key(&mut store) {
        Ok(k) => k,
        Err(e) => {
            eprintln!("esp32-iroh: device key in {}: {e}", store.0.display());
            std::process::exit(1);
        }
    };
    let client = jonggrang_sdk::Client::new(key)
        .with_dns_resolver(esp32_iroh::dns::resolver())
        .with_client_name("esp32-iroh");
    let mut out = esp32_iroh::print;
    tokio::select! {
        _ = esp32_iroh::run(&client, &mut store, &cfg, &mut out) => {}
        _ = tokio::signal::ctrl_c() => {}
    }
}
