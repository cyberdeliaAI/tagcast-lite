fn main() {
    println!("cargo:rerun-if-changed=assets/windows.rc");
    println!("cargo:rerun-if-changed=assets/windows.ico");
    embed_resource::compile_for(
        "assets/windows.rc",
        ["tagcast-player"],
        embed_resource::ParamsIncludeDirs(["assets"]),
    )
    .manifest_required()
    .expect("could not embed the Windows application icon");
}
