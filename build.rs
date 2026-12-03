fn main() {
    #[cfg(windows)]
    if std::env::var("CARGO_CFG_TARGET_OS").is_ok_and(|os| os == "windows") {
        println!("cargo:rerun-if-changed=assets/recoder.rc");
        println!("cargo:rerun-if-changed=assets/recoder.ico");
        embed_resource::compile("assets/recoder.rc", embed_resource::NONE)
            .manifest_required()
            .expect("could not embed Recoder's Windows icon");
    }
}
