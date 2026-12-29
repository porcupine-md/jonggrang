idf_component_register(SRCS main.c
                       INCLUDE_DIRS "."
                       REQUIRES jonggrang esp_wifi esp_netif nvs_flash esp_driver_gpio lwip)
