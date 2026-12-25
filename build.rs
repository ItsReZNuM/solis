use embed_manifest::{embed_manifest, empty_manifest, manifest::HeapType};

fn main() {
    // Windows'un yeni bellek yöneticisi aynı işi yaklaşık onda bir az bellekle görüyor.
    embed_manifest(empty_manifest().heap_type(HeapType::SegmentHeap)).expect("exe bildirimi eklenemedi");
    let config = slint_build::CompilerConfiguration::new()
        .with_edition((1, 19))
        .with_bundled_translations("lang")
        .with_default_translation_context(slint_build::DefaultTranslationContext::None)
        // Simgeler exe'nin içinde olsun, proje klasörü taşınsa da çalışsın.
        .embed_resources(slint_build::EmbedResourcesKind::EmbedFiles);
    slint_build::compile_with_config("ui/bar.slint", config).expect("ui/bar.slint derlenemedi");
}
