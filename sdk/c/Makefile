# jonggrang C SDK (MIT). POSIX build of the library, the unit tests and the
# POSIX example. ESP-IDF and Arduino build from their own examples.
#
#   make            library + POSIX example (build/)
#   make test       unit tests (shared vectors) + the POSIX example against
#                   a real lite daemon (cargo test -p jg-cli --test sdk_c,
#                   cargo test -p jonggrang-sdk --test c_api)
#   make unit       unit tests only (incl. the API coverage against the spec
#                   and the pairing URI vectors)
#   make api        regenerate src/jg_api.[ch] from docs/api/jonggrang-api.json
#   make size       code size of the library (footprint)

CC      ?= cc
CFLAGS  ?= -O2
WARN    := -std=c99 -Wall -Wextra -Werror -pedantic
ALLCFLAGS := $(WARN) $(CFLAGS) -Isrc
B       := build

LIB_SRC := src/jg_client.c src/jg_pair_uri.c src/jg_api.c src/jg_lite.c src/jg_json.c src/jg_crypto.c src/jg_sha256.c \
           src/monocypher/monocypher.c src/monocypher/monocypher-ed25519.c
LIB_OBJ := $(patsubst src/%.c,$(B)/%.o,$(LIB_SRC))
HDRS    := $(wildcard src/*.h src/monocypher/*.h)

ROOT    := $(abspath ../..)
CARGO   ?= cargo

.PHONY: all unit test size clean api

all: $(B)/libjonggrang.a $(B)/jg-posix

$(B)/%.o: src/%.c $(HDRS)
	@mkdir -p $(dir $@)
	$(CC) $(ALLCFLAGS) -c $< -o $@

$(B)/libjonggrang.a: $(LIB_OBJ)
	rm -f $@
	ar rcs $@ $^

$(B)/jg-posix: examples/posix/main.c examples/posix/posix_transport.c examples/posix/posix_transport.h $(B)/libjonggrang.a
	$(CC) $(ALLCFLAGS) -D_POSIX_C_SOURCE=200809L -Iexamples/posix -o $@ \
		examples/posix/main.c examples/posix/posix_transport.c $(B)/libjonggrang.a

$(B)/test_lite: tests/test_lite.c $(B)/libjonggrang.a
	$(CC) $(ALLCFLAGS) -o $@ tests/test_lite.c $(B)/libjonggrang.a

$(B)/test_pair_uri: tests/test_pair_uri.c $(B)/libjonggrang.a
	$(CC) $(ALLCFLAGS) -o $@ tests/test_pair_uri.c $(B)/libjonggrang.a

$(B)/test_api: tests/test_api.c $(B)/libjonggrang.a
	$(CC) $(ALLCFLAGS) -o $@ tests/test_api.c $(B)/libjonggrang.a

unit: $(B)/test_lite $(B)/test_api $(B)/test_pair_uri
	$(B)/test_lite tests/lite_vectors.txt
	$(B)/test_pair_uri $(ROOT)/docs/api/pair-uri-vectors.json
	$(B)/test_api $(ROOT)/docs/api/jonggrang-api.json

test: unit $(B)/jg-posix
	cd $(ROOT) && JG_SDK_C_POSIX=$(abspath $(B)/jg-posix) $(CARGO) test -q -p jg-cli --test sdk_c
	cd $(ROOT) && JG_SDK_C_POSIX=$(abspath $(B)/jg-posix) $(CARGO) test -q -p jonggrang-sdk --test c_api

# Regenerate src/jg_api.[ch] (and the Rust SDK's api) from the API spec.
api:
	python3 $(ROOT)/crates/jonggrang-sdk/gen/gen_api.py

# Footprint: the library as linked into a program that uses every call
# (gc-sections drops the Monocypher parts the SDK does not use).
size: $(B)/jg-posix
	@$(MAKE) --no-print-directory $(B)/size-os/jg-posix
	@size $(B)/size-os/jg-posix | tail -1 | awk '{print "jg-posix -Os text+data+bss:", $$1, $$2, $$3}'

$(B)/size-os/jg-posix: $(LIB_SRC) examples/posix/main.c examples/posix/posix_transport.c $(HDRS)
	@mkdir -p $(dir $@)
	$(CC) $(WARN) -Os -ffunction-sections -fdata-sections -Wl,--gc-sections -Isrc -Iexamples/posix \
		-D_POSIX_C_SOURCE=200809L -o $@ $(LIB_SRC) examples/posix/main.c examples/posix/posix_transport.c

clean:
	rm -rf $(B)
