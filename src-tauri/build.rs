fn main() {
    // The exe's icon is embedded by this script, so a changed icon must re-run it.
    println!("cargo:rerun-if-changed=icons");
    println!("cargo:rerun-if-changed=tauri.conf.json");
    tauri_build::build();
    compile_telemetry_protos();
}

/// Generates the game telemetry client from `protos/`. protox is a pure-Rust protobuf compiler, so no
/// protoc install is needed.
fn compile_telemetry_protos() {
    let root = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../protos");
    let protos = ["sc/game/telemetry/v1/api.proto", "sc/game/telemetry/v1/types.proto"];
    for p in &protos {
        println!("cargo:rerun-if-changed={}", root.join(p).display());
    }
    let fds = protox::compile(protos, [&root]).expect("failed to compile telemetry protos");
    tonic_build::configure()
        .build_server(false)
        .build_transport(false)
        .compile_fds(fds)
        .expect("failed to generate telemetry client");
}
