fn main() {
    println!("cargo:rerun-if-env-changed=WIFI_CONFIG");
    println!("cargo:rerun-if-env-changed=JG_TICKET");
    println!("cargo:rerun-if-env-changed=JG_PAIR_CODE");
    println!("cargo:rerun-if-env-changed=JG_DEVICE_NAME");
    println!("cargo:rerun-if-env-changed=JG_EVENT_KINDS");
    println!("cargo:rerun-if-env-changed=JG_PROJECT");
    // ESP-IDF's link arguments and cfgs, only when building for the chip
    // (the host test builds this crate for the PC).
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("espidf") {
        embuild::espidf::sysenv::output();
    }
}
