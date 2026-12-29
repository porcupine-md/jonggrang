/* jonggrang status on an ESP32 with ESP-IDF 5.x (MIT).
 *
 * Joins Wi-Fi, pairs on first boot (CONFIG_JG_PAIR_CODE), then every
 * CONFIG_JG_POLL_SECONDS prints the board summary and the reviews waiting
 * on the serial console. Pressing the button (GPIO 0, the BOOT button)
 * approves the oldest review. The device seed lives in NVS. */
#include <string.h>

#include "driver/gpio.h"
#include "esp_event.h"
#include "esp_log.h"
#include "esp_netif.h"
#include "esp_random.h"
#include "esp_wifi.h"
#include "freertos/FreeRTOS.h"
#include "freertos/event_groups.h"
#include "freertos/task.h"
#include "lwip/netdb.h"
#include "lwip/sockets.h"
#include "nvs.h"
#include "nvs_flash.h"

#include "jonggrang.h"

static const char *TAG = "jonggrang";

/* --- the transport on lwIP sockets --- */

typedef struct {
    int fd;
} lwip_socket;

static int sock_connect(void *ctx, const char *host, uint16_t port)
{
    lwip_socket *s = (lwip_socket *)ctx;
    struct addrinfo hints = {.ai_family = AF_INET, .ai_socktype = SOCK_STREAM};
    struct addrinfo *res;
    char service[8];
    snprintf(service, sizeof service, "%u", (unsigned)port);
    if (getaddrinfo(host, service, &hints, &res) != 0 || !res) {
        return -1;
    }
    s->fd = socket(res->ai_family, res->ai_socktype, 0);
    if (s->fd >= 0 && connect(s->fd, res->ai_addr, res->ai_addrlen) != 0) {
        close(s->fd);
        s->fd = -1;
    }
    freeaddrinfo(res);
    return s->fd >= 0 ? 0 : -1;
}

static int sock_send(void *ctx, const uint8_t *data, size_t len)
{
    int n = send(((lwip_socket *)ctx)->fd, data, len, 0);
    return n > 0 ? n : -1;
}

static int sock_recv(void *ctx, uint8_t *buf, size_t cap, uint32_t timeout_ms)
{
    lwip_socket *s = (lwip_socket *)ctx;
    struct timeval tv = {.tv_sec = timeout_ms / 1000, .tv_usec = (timeout_ms % 1000) * 1000};
    int n;
    setsockopt(s->fd, SOL_SOCKET, SO_RCVTIMEO, &tv, sizeof tv);
    n = recv(s->fd, buf, cap, 0);
    if (n < 0 && (errno == EAGAIN || errno == EWOULDBLOCK)) {
        return 0;
    }
    return n > 0 ? n : -1;
}

static void sock_close(void *ctx)
{
    lwip_socket *s = (lwip_socket *)ctx;
    if (s->fd >= 0) {
        close(s->fd);
    }
    s->fd = -1;
}

static int hw_random(void *ctx, uint8_t *buf, size_t len)
{
    (void)ctx;
    esp_fill_random(buf, len); /* the hardware RNG: Wi-Fi is on, so it is a true RNG */
    return 0;
}

/* --- Wi-Fi --- */

static EventGroupHandle_t wifi_events;
#define WIFI_UP BIT0

static void on_wifi(void *arg, esp_event_base_t base, int32_t id, void *data)
{
    (void)arg;
    (void)data;
    if (base == WIFI_EVENT && (id == WIFI_EVENT_STA_START || id == WIFI_EVENT_STA_DISCONNECTED)) {
        xEventGroupClearBits(wifi_events, WIFI_UP);
        esp_wifi_connect();
    } else if (base == IP_EVENT && id == IP_EVENT_STA_GOT_IP) {
        xEventGroupSetBits(wifi_events, WIFI_UP);
    }
}

static void wifi_start(void)
{
    wifi_init_config_t init = WIFI_INIT_CONFIG_DEFAULT();
    wifi_config_t cfg = {0};
    wifi_events = xEventGroupCreate();
    ESP_ERROR_CHECK(esp_netif_init());
    ESP_ERROR_CHECK(esp_event_loop_create_default());
    esp_netif_create_default_wifi_sta();
    ESP_ERROR_CHECK(esp_wifi_init(&init));
    ESP_ERROR_CHECK(esp_event_handler_register(WIFI_EVENT, ESP_EVENT_ANY_ID, on_wifi, NULL));
    ESP_ERROR_CHECK(esp_event_handler_register(IP_EVENT, IP_EVENT_STA_GOT_IP, on_wifi, NULL));
    strncpy((char *)cfg.sta.ssid, CONFIG_JG_WIFI_SSID, sizeof cfg.sta.ssid);
    strncpy((char *)cfg.sta.password, CONFIG_JG_WIFI_PASSWORD, sizeof cfg.sta.password);
    ESP_ERROR_CHECK(esp_wifi_set_mode(WIFI_MODE_STA));
    ESP_ERROR_CHECK(esp_wifi_set_config(WIFI_IF_STA, &cfg));
    ESP_ERROR_CHECK(esp_wifi_start());
    xEventGroupWaitBits(wifi_events, WIFI_UP, pdFALSE, pdTRUE, portMAX_DELAY);
}

/* --- the device key and pairing state in NVS --- */

static void load_seed(uint8_t seed[32], uint8_t *paired)
{
    nvs_handle_t h;
    size_t n = 32;
    ESP_ERROR_CHECK(nvs_open("jonggrang", NVS_READWRITE, &h));
    if (nvs_get_blob(h, "seed", seed, &n) != ESP_OK || n != 32) {
        esp_fill_random(seed, 32);
        ESP_ERROR_CHECK(nvs_set_blob(h, "seed", seed, 32));
        ESP_ERROR_CHECK(nvs_commit(h));
    }
    if (nvs_get_u8(h, "paired", paired) != ESP_OK) {
        *paired = 0;
    }
    nvs_close(h);
}

static void save_paired(void)
{
    nvs_handle_t h;
    if (nvs_open("jonggrang", NVS_READWRITE, &h) == ESP_OK) {
        nvs_set_u8(h, "paired", 1);
        nvs_commit(h);
        nvs_close(h);
    }
}

/* --- the app --- */

static uint8_t rx[2048 + 2];
static uint8_t tx[1024 + 2];
static char line[6144];

static void report(jg_client *c, int err, const char *what)
{
    if (err == JG_EREFUSED || err == JG_ECLOSED) {
        ESP_LOGW(TAG, "%s: refused (%u): %s", what, (unsigned)c->close_code, c->close_reason);
    } else {
        ESP_LOGW(TAG, "%s: %s", what, jg_strerror(err));
    }
}

/* Connects, prints the status and the reviews; approves the oldest when
 * approve is set. */
static void poll_once(jg_client *c, int approve)
{
    const char *text;
    size_t len, pos = 0, count = 0;
    jg_span list, item, v;
    char oldest[96] = "";
    int r = jg_operator_open(c, CONFIG_JG_HOST, CONFIG_JG_PORT, CONFIG_JG_DEVICE_NAME);
    if (r != JG_OK) {
        report(c, r, "connect");
        return;
    }
    if ((r = jg_team_status(c, NULL, &text, &len)) == JG_OK) {
        printf("board: %.*s%s\n", (int)(len > 600 ? 600 : len), text, len > 600 ? "..." : "");
    } else {
        report(c, r, "team_status");
    }
    if ((r = jg_reviews(c, NULL, &text, &len)) == JG_OK && jg_json_get(text, len, "", &list)) {
        while (jg_json_next(list, &pos, &item)) {
            if (count++ == 0 && jg_json_get(item.p, item.n, "id", &v)) {
                jg_json_str(v, oldest, sizeof oldest);
            }
        }
        printf("reviews waiting: %u%s%s\n", (unsigned)count, count ? ", oldest " : "", oldest);
    } else if (r != JG_OK) {
        report(c, r, "reviews");
    }
    if (approve && oldest[0]) {
        r = jg_review_approve(c, NULL, oldest, "approved from the ESP32 button", &text, &len);
        if (r == JG_OK) {
            printf("approved %s: %s\n", oldest, text);
        } else {
            report(c, r, "review_approve");
        }
    } else if (approve) {
        printf("nothing to approve\n");
    }
    jg_close(c);
}

void app_main(void)
{
    static jg_client c;
    static jg_transport io;
    static lwip_socket sock = {.fd = -1};
    uint8_t seed[32], host_id[32], paired = 0;
    char idhex[65];
    esp_err_t e = nvs_flash_init();
    if (e == ESP_ERR_NVS_NO_FREE_PAGES || e == ESP_ERR_NVS_NEW_VERSION_FOUND) {
        ESP_ERROR_CHECK(nvs_flash_erase());
        ESP_ERROR_CHECK(nvs_flash_init());
    }
    gpio_set_direction(CONFIG_JG_BUTTON_GPIO, GPIO_MODE_INPUT);
    gpio_set_pull_mode(CONFIG_JG_BUTTON_GPIO, GPIO_PULLUP_ONLY);
    wifi_start();

    load_seed(seed, &paired);
    if (jg_hex_decode(CONFIG_JG_HOST_ID, host_id, 32) != JG_OK) {
        ESP_LOGE(TAG, "set CONFIG_JG_HOST_ID (64 hex digits) in menuconfig");
        return;
    }
    io.ctx = &sock;
    io.connect = sock_connect;
    io.send = sock_send;
    io.recv = sock_recv;
    io.close = sock_close;
    jg_client_init(&c, &io, hw_random, NULL, seed, host_id, rx, sizeof rx, tx, sizeof tx, line,
                   sizeof line);
    memset(seed, 0, sizeof seed);
    jg_hex_encode(c.device_id, 32, idhex);
    ESP_LOGI(TAG, "device id %s", idhex);

    if (!paired && CONFIG_JG_PAIR_CODE[0]) {
        char mode[16];
        int r;
        ESP_LOGI(TAG, "pairing: approve '%s' on the host", CONFIG_JG_DEVICE_NAME);
        r = jg_pair(&c, CONFIG_JG_HOST, CONFIG_JG_PORT, CONFIG_JG_PAIR_CODE,
                    CONFIG_JG_DEVICE_NAME, mode, sizeof mode, NULL);
        if (r == JG_OK) {
            ESP_LOGI(TAG, "paired as %s", mode);
            save_paired();
        } else {
            report(&c, r, "pair");
        }
    }

    for (;;) {
        int pressed = 0;
        TickType_t until = xTaskGetTickCount() + pdMS_TO_TICKS(CONFIG_JG_POLL_SECONDS * 1000);
        poll_once(&c, 0);
        while (xTaskGetTickCount() < until && !pressed) {
            pressed = gpio_get_level(CONFIG_JG_BUTTON_GPIO) == 0;
            vTaskDelay(pdMS_TO_TICKS(50));
        }
        if (pressed) {
            poll_once(&c, 1);
            while (gpio_get_level(CONFIG_JG_BUTTON_GPIO) == 0) {
                vTaskDelay(pdMS_TO_TICKS(50));
            }
        }
    }
}
