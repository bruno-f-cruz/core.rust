# harp-net

This no_std adapter serves the shared Harp device runtime over one Embassy TCP socket. It buffers complete requests, tracks partial sends and drains register dumps before processing further requests. The [Wi-Fi examples](../../docs/src/getting-started/wifi.md) supply the radio, credential configuration and reset handling.
