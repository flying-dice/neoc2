# How fast the network is, next to Lute

For #32. The trial in the commit before this one breaks the order of results, so nothing here is meant for `main` as it is.

1. Get Lute 1.0.0 and build neoc: `cargo build --release -p neoc-cli`.
2. Build the other side: `gcc -O2 -D_GNU_SOURCE -pthread peer.c -o /tmp/peer`.
3. `python3 measure.py LUTE NEOC /tmp/peer 7` prints the medians. One round takes about 10 seconds.

`order.luau` needs a file `g` beside it. With Lute 1.0.0 and with `main` at 262b85de it prints `file`, `asked`, `t`, `got it`. With the trial,
`t` comes before `asked`, and the request fails.
