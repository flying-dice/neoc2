# 1 million calls with a string
# From a script into C++, on Luau's own API. bench/src/main.rs has the functions.
exec "$RELEASE/bench" cpp size 1000000 >/dev/null # it checks its result itself
