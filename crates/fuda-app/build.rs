// Slint の UI ファイルをビルド時にコンパイルする（SPEC §9.1）
fn main() -> Result<(), Box<dyn std::error::Error>> {
    // debug プロファイル（cargo test や開発ビルド）では ElementHandle 検索・MCP 内省用の
    // デバッグ情報を自動出力し、release ビルドでは SLINT_EMIT_DEBUG_INFO 未設定なら含めない
    if std::env::var("PROFILE").as_deref() == Ok("debug") {
        let config = slint_build::CompilerConfiguration::new().with_debug_info(true);
        slint_build::compile_with_config("ui/app.slint", config)?;
    } else {
        slint_build::compile("ui/app.slint")?;
    }
    Ok(())
}
