// Credentials are embedded at build time. The defaults are for a test network.
pub const SSID: &str = match option_env!("HARP_WIFI_SSID") {
    Some(value) => value,
    None => "harp-fixture",
};
pub const PASSWORD: &str = match option_env!("HARP_WIFI_PASSWORD") {
    Some(value) => value,
    None => "harp-test-only",
};
