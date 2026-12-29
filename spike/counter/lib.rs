use neoc_module::{Methods, Module, Object, ScriptObject};

struct Counter(f64);

impl ScriptObject for Counter {
    const NAME: &'static str = "Counter";

    fn methods(methods: Methods<Self>) -> Methods<Self> {
        methods.add("advance", advance).add("close", close)
    }
}

fn advance(counter: &mut Counter) -> f64 {
    counter.0 += 1.0;
    counter.0
}

fn close(_: Object<Counter>) {}

neoc_module::export!(|| Module::new().function("new", || Object::new(Counter(0.0))));
