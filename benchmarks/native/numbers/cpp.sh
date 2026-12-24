# 1 million calls with two numbers
# From a script into C++, on Luau's own API. bench/src/main.rs has the functions.
exec "$RELEASE/bench" cpp typed 1000000 >/dev/null # it checks its result itself
