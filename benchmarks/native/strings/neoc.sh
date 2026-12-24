# 1 million calls with a string
# From a script into Rust. bench/src/main.rs has the functions.
exec "$RELEASE/bench" rust size 1000000 >/dev/null # it checks its result itself
