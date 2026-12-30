# The jonggrang C SDK as an ESP-IDF component. Copy this directory into
# your project's components/ (adjust SDK to where sdk/c lives), or point
# EXTRA_COMPONENT_DIRS at it.
set(SDK ${CMAKE_CURRENT_LIST_DIR}/../../../..)
idf_component_register(
    SRCS
        ${SDK}/src/jg_client.c
        ${SDK}/src/jg_pair_uri.c
        ${SDK}/src/jg_api.c
        ${SDK}/src/jg_lite.c
        ${SDK}/src/jg_json.c
        ${SDK}/src/jg_crypto.c
        ${SDK}/src/jg_sha256.c
        ${SDK}/src/monocypher/monocypher.c
        ${SDK}/src/monocypher/monocypher-ed25519.c
    INCLUDE_DIRS ${SDK}/src)
