# What was tested where

Made by `python3 tests/conformance.py --comp=COMPILER` from the files in `tests/conformance`. Do not edit it by hand.
A cell says passed / failed / not run. A system without a column has not been tested with this script.

| Suite | linux-x64 (Ubuntu 24.04.5 LTS) | macos-arm64 (macOS 26.7.3) | windows-x64 (Windows build 26300) |
| :--- | :--- | :--- | :--- |
| runtime-llvm: std and its runtime, LLVM | 289 / 0 / 0, `df84822c06`, 2027-01-02 | not run | 286 / 0 / 0, `b19667ba6f with changes`, 2027-01-02 |
| runtime-kiln: std and its runtime, Kiln | 293 / 0 / 0, `df84822c06`, 2027-01-02 | not run | 290 / 0 / 0, `b19667ba6f with changes`, 2027-01-02 |
| tls-client: TLS for clients and databases | 299 / 0 / 0, `df84822c06`, 2027-01-02 | 267 / 0 / 8, `190aceb5de`, 2027-01-02 | 287 / 0 / 2, `b19667ba6f`, 2027-01-02 |
| tls-server: TLS for servers, HTTPS of std.web | 112 / 0 / 0, `a3a6875628`, 2027-01-02 | 2 / 0 / 0, `190aceb5de`, 2027-01-02 | 116 / 0 / 8, `b19667ba6f`, 2027-01-02 |
| docs: the examples of the docs | 28 / 0 / 0, `df84822c06`, 2027-01-02 | 28 / 0 / 0, `190aceb5de`, 2027-01-02 | 28 / 0 / 0, `b19667ba6f with changes`, 2027-01-02 |

## macos-arm64: not run

- **tls-client:** 3 MB in both directions at once [llvm], 3 MB in both directions at once [kiln], the server changes the keys and asks for new ones [llvm], the server changes the keys and asks for new ones [kiln], the server changes the keys [llvm], the server changes the keys [kiln], memory of 800 connections [llvm], memory of 800 connections [kiln]

## windows-x64: not run

- **tls-client:** memory of 800 connections [llvm], memory of 800 connections [kiln]
- **tls-server:** memory of 800 clients [llvm], std.web: HTTP/2 [llvm], std.web: HTTP/2, 2 MB [llvm], std.web: servers that end let go of the certificate [llvm], memory of 800 clients [kiln], std.web: HTTP/2 [kiln], std.web: HTTP/2, 2 MB [kiln], std.web: servers that end let go of the certificate [kiln]
