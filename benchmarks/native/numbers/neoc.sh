# 1 million calls with two numbers
# From a script into Rust. bench/src/main.rs has the functions.
exec "$RELEASE/bench" rust typed 1000000 >/dev/null # it checks its result itself
