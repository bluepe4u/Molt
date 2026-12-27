use molt::{agent::*, provider::*};
use std::sync::atomic::AtomicBool;
fn main() {
    let a: Vec<String> = std::env::args().collect();
    let mut s = Session::new(std::path::Path::new(&a[1]).canonicalize().unwrap());
    s.model = Model::new(Provider::Ollama);
    let stop = AtomicBool::new(false);
    let r = s
        .submit("t".into(), None)
        .run_with(&stop, |_, _| Ok(Completion::shell(a[2].clone(), 600)));
    s.receive(r);
    let call = s.review().unwrap().call;
    let t = std::time::Instant::now();
    match s.approve(call).unwrap().run(&stop) {
        Ok(Reply::Shell { output, .. }) => println!("{output}"),
        Err(e) => println!("ERR {e}"),
        _ => (),
    }
    if std::env::var_os("TIME").is_some() {
        eprintln!("took {:?}", t.elapsed());
    }
}
