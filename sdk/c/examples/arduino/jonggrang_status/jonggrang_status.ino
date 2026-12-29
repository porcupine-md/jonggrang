// jonggrang status on an ESP32 with the Arduino core (MIT).
//
// Install sdk/c as a library (copy or symlink it into your Arduino
// libraries folder as "jonggrang"), fill in the settings below, flash, and
// open the serial monitor at 115200. First boot pairs with PAIR_CODE; then
// every 30 s it prints the board and the reviews waiting. The BOOT button
// (GPIO 0) approves the oldest review. The device seed is kept in flash
// (Preferences).
#include <Preferences.h>
#include <WiFi.h>
#include <esp_random.h>
#include <jonggrang.h>

// --- settings ---
const char *WIFI_SSID = "your-ssid";
const char *WIFI_PASSWORD = "your-password";
const char *HOST = "192.168.1.10";  // a lite address from `tunnel pair --lite`
const uint16_t PORT = 7394;
const char *HOST_ID = "";            // 64 hex digits from `tunnel pair --lite`
const char *PAIR_CODE = "";          // the one-time code, first boot only
const char *DEVICE_NAME = "esp32-arduino";
const int BUTTON = 0;
const unsigned long POLL_MS = 30000;

// --- the transport on WiFiClient ---
static WiFiClient net;

static int t_connect(void *, const char *host, uint16_t port) {
  return net.connect(host, port) ? 0 : -1;
}

static int t_send(void *, const uint8_t *data, size_t len) {
  size_t n = net.write(data, len);
  return n > 0 ? (int)n : -1;
}

static int t_recv(void *, uint8_t *buf, size_t cap, uint32_t timeout_ms) {
  unsigned long start = millis();
  while (!net.available()) {
    if (!net.connected()) return -1;
    if (millis() - start >= timeout_ms) return 0;
    delay(2);
  }
  int n = net.read(buf, cap);
  return n > 0 ? n : -1;
}

static void t_close(void *) { net.stop(); }

static int hw_random(void *, uint8_t *buf, size_t len) {
  esp_fill_random(buf, len);  // the hardware RNG (true random with Wi-Fi on)
  return 0;
}

static jg_transport io = {nullptr, t_connect, t_send, t_recv, t_close};
static uint8_t rx[2048 + 2];
static uint8_t tx[1024 + 2];
static char line[6144];
static jg_client client;
static Preferences prefs;
static unsigned long last_poll = 0;

static void report(int err, const char *what) {
  Serial.printf("%s: %s", what, jg_strerror(err));
  if (err == JG_EREFUSED || err == JG_ECLOSED)
    Serial.printf(" (%u): %s", (unsigned)client.close_code, client.close_reason);
  Serial.println();
}

static void poll_once(bool approve) {
  const char *text;
  size_t len, pos = 0, count = 0;
  jg_span list, item, v;
  char oldest[96] = "";
  int r = jg_operator_open(&client, HOST, PORT, DEVICE_NAME);
  if (r != JG_OK) return report(r, "connect");
  if ((r = jg_team_status(&client, nullptr, &text, &len)) == JG_OK)
    Serial.printf("board: %.*s\n", (int)(len > 600 ? 600 : len), text);
  else
    report(r, "team_status");
  if ((r = jg_reviews(&client, nullptr, &text, &len)) == JG_OK && jg_json_get(text, len, "", &list)) {
    while (jg_json_next(list, &pos, &item))
      if (count++ == 0 && jg_json_get(item.p, item.n, "id", &v)) jg_json_str(v, oldest, sizeof oldest);
    Serial.printf("reviews waiting: %u %s\n", (unsigned)count, oldest);
  }
  if (approve && oldest[0]) {
    r = jg_review_approve(&client, nullptr, oldest, "approved from the Arduino button", &text, &len);
    if (r == JG_OK) Serial.printf("approved %s: %s\n", oldest, text);
    else report(r, "review_approve");
  }
  jg_close(&client);
}

void setup() {
  Serial.begin(115200);
  pinMode(BUTTON, INPUT_PULLUP);
  WiFi.begin(WIFI_SSID, WIFI_PASSWORD);
  while (WiFi.status() != WL_CONNECTED) delay(200);

  uint8_t seed[32], host_id[32];
  prefs.begin("jonggrang", false);
  if (prefs.getBytes("seed", seed, 32) != 32) {
    esp_fill_random(seed, 32);
    prefs.putBytes("seed", seed, 32);
  }
  if (jg_hex_decode(HOST_ID, host_id, 32) != JG_OK) {
    Serial.println("set HOST_ID (64 hex digits) in the sketch");
    for (;;) delay(1000);
  }
  jg_client_init(&client, &io, hw_random, nullptr, seed, host_id, rx, sizeof rx, tx, sizeof tx,
                 line, sizeof line);
  memset(seed, 0, sizeof seed);
  char idhex[65];
  jg_hex_encode(client.device_id, 32, idhex);
  Serial.printf("device id %s\n", idhex);

  if (!prefs.getBool("paired", false) && PAIR_CODE[0]) {
    char mode[16];
    Serial.printf("pairing: approve '%s' on the host\n", DEVICE_NAME);
    int r = jg_pair(&client, HOST, PORT, PAIR_CODE, DEVICE_NAME, mode, sizeof mode, nullptr);
    if (r == JG_OK) {
      Serial.printf("paired as %s\n", mode);
      prefs.putBool("paired", true);
    } else {
      report(r, "pair");
    }
  }
  poll_once(false);
  last_poll = millis();
}

void loop() {
  if (digitalRead(BUTTON) == LOW) {
    poll_once(true);
    while (digitalRead(BUTTON) == LOW) delay(20);
    last_poll = millis();
  } else if (millis() - last_poll >= POLL_MS) {
    poll_once(false);
    last_poll = millis();
  }
  delay(20);
}
