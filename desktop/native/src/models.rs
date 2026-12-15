use std::path::Path;

use serde_json::Value;

pub const HY_FILE: &str = "HY-MT1.5-1.8B-Q4_K_M.gguf";
pub const LLAMA_ARCHIVE: &str = "llama-b12843-bin-win-cpu-x64.zip";
const JA_SP: &str = "25103859c8bbbe317e69b07551c55c53dc7943eebf078c56fbf5bc7f96d63289";
const ZH_SP: &str = "fe81460cde65383464718c26789ff8c5d818719c3f2c2c3cd36f42532579c56e";

pub struct Asset {
    pub path: &'static str,
    pub size: u64,
    pub hash: &'static str,
    pub sources: Vec<String>,
}

fn asset(path: &'static str, size: u64, hash: &'static str, sources: &[&str]) -> Asset {
    Asset {
        path,
        size,
        hash,
        sources: sources.iter().map(|url| String::from(*url)).collect(),
    }
}

fn hf(path: &str, hosts: &[&str]) -> Vec<String> {
    hosts
        .iter()
        .map(|host| format!("https://{host}/{path}"))
        .collect()
}

pub fn recognition() -> Vec<Asset> {
    let sense = "csukuangfj/sherpa-onnx-sense-voice-zh-en-ja-ko-yue-2024-07-17";
    let other = "chris-cao/sherpa-onnx-sense-voice-zh-en-ja-ko-yue-int8-2024-07-17";
    let scope = "https://modelscope.cn/models/WEAAEW/sherpa-onnx-sense-voice-zh-en-ja-ko-yue-2024-07-17/resolve/master/";
    let mirrors = ["huggingface.co", "hf-mirror.com"];
    let mut tokens = hf(&format!("{sense}/resolve/main/tokens.txt"), &mirrors);
    tokens.push(format!("{scope}tokens.txt"));
    let mut weights = hf(&format!("{sense}/resolve/main/model.int8.onnx"), &mirrors);
    weights.push(format!("{scope}model.int8.onnx"));
    for backup in [other, "twmht/sherpa-onnx-sense-voice-small"] {
        weights.extend(hf(
            &format!("{backup}/resolve/main/model.int8.onnx"),
            &mirrors,
        ));
    }
    vec![
        asset("silero_vad.onnx", 643854, "9e2449e1087496d8d4caba907f23e0bd3f78d91fa552479bb9c23ac09cbb1fd6", &[
            "https://github.com/k2-fsa/sherpa-onnx/releases/download/asr-models/silero_vad.onnx",
            "https://huggingface.co/daxpatel235/silero-vad/resolve/main/silero_vad.onnx",
            "https://hf-mirror.com/daxpatel235/silero-vad/resolve/main/silero_vad.onnx",
            "https://huggingface.co/LlamaPal/silero-vad/resolve/main/silero_vad.onnx",
            "https://hf-mirror.com/LlamaPal/silero-vad/resolve/main/silero_vad.onnx",
            "https://raw.githubusercontent.com/maxwhipw/marmalade-stt-android/main/app/src/main/assets/vad/silero_vad.onnx",
        ]),
        Asset { path: "sense-voice/tokens.txt", size: 315894, hash: "f449eb28dc567533d7fa59be34e2abca8784f771850c78a47fb731a31429a1dc", sources: tokens },
        Asset { path: "sense-voice/model.int8.onnx", size: 239233841, hash: "c71f0ce00bec95b07744e116345e33d8cbbe08cef896382cf907bf4b51a2cd51", sources: weights },
    ]
}

pub fn translation(direction: &str, runtime: &Path, state: &Path) -> Vec<Asset> {
    let hub = "itorr/nowsub-models/resolve/b40d74821d4b7fc4ba4cc7a3ec0e8b0f08c6c1c8";
    let hub_hosts = [
        "huggingface.co",
        "hf-mirror.com",
        "hf-mirror.net",
        "aifasthub.com",
    ];
    let marian = |name, size, hash| {
        let github = format!(
            "https://github.com/itorr/nowsub-models/releases/download/marian-int8-v1/{direction}-{name}"
        );
        let mut sources = vec![
            format!("https://nowsub-models.magiconch.com/marian-int8/v1/{direction}/{name}"),
            github.clone(),
        ];
        sources.extend(hf(&format!("{hub}/{direction}/{name}"), &hub_hosts));
        sources.extend(
            ["https://gh-proxy.com", "https://ghfast.top"]
                .map(|mirror| format!("{mirror}/{github}")),
        );
        Asset {
            path: name,
            size,
            hash,
            sources,
        }
    };
    let sp = |path, hash| {
        let (language, zhja, jazh) = if hash == JA_SP {
            ("ja", "target", "source")
        } else {
            ("zh", "source", "target")
        };
        let mut sources = vec![format!(
            "https://nowsub-models.magiconch.com/marian-int8/v1/vocab/{language}.spm"
        )];
        sources.extend(hf(
            &format!("shun89/opus-mt-zh-ja/resolve/4d6641c993017ec68c740c138b57d8c93b26124f/{zhja}.spm"),
            &hub_hosts,
        ));
        sources.extend(hf(
            &format!("shun89/opus-mt-ja-zh/resolve/0728b51b9be02330f7bce262a4d47f611fd3a2a4/{jazh}.spm"),
            &hub_hosts,
        ));
        sources.extend(hf(
            &format!("suirenka/opus-mt-ja-zh/resolve/main/{jazh}.spm"),
            &hub_hosts[..2],
        ));
        Asset {
            path,
            size: 1312134,
            hash,
            sources,
        }
    };
    let bergamot = |name, size, hash, location| {
        let mut sources = vec![
            format!("https://firefox-settings-attachments.cdn.mozilla.net/{location}"),
            format!("https://nowsub-models.magiconch.com/bergamot-int8/v1/{direction}/{name}"),
        ];
        if direction == "zh-en" {
            sources.extend(hf(
                &format!("TiberiuCristianLeon/Bergamot/resolve/18008da9d2922dde09dae47f5fee71cac4253701/base-memory/zhen/{name}"),
                &hub_hosts,
            ));
            sources.extend(hf(
                &format!("AbrahamPJ/nightmare-translate/resolve/44153b448069f058857efa1dd11516a4427a89da/zhen/{name}"),
                &hub_hosts,
            ));
        } else if name != "lex.50.50.enzh.s2t.bin" {
            // The community mirror carries a different English-to-Chinese shortlist.
            sources.extend(hf(
                &format!("TiberiuCristianLeon/Bergamot/resolve/18008da9d2922dde09dae47f5fee71cac4253701/base-memory/enzh/{name}"),
                &hub_hosts,
            ));
        }
        Asset {
            path: name,
            size,
            hash,
            sources,
        }
    };
    let mut models = match direction {
        "zh-en" => vec![
            bergamot(
                "vocab.zhen.spm",
                1359697,
                "dff594318ab7d8b7b60b844ab98ebe6b932ae8045fab15235404c787715965b3",
                "main-workspace/translations-models/17ff5d42-6d4c-42f8-ad3c-b8042b5bafa7.spm",
            ),
            bergamot(
                "model.zhen.intgemm.alphas.bin",
                43977787,
                "5cd149601802fc8a18124a1c1306144dbbedc058630c4ddb2d53aa76fa9c7c06",
                "main-workspace/translations-models/715efbde-c974-4696-981a-83c0c5f82ad5.bin",
            ),
            bergamot(
                "lex.50.50.zhen.s2t.bin",
                9219192,
                "8524dd4c93ffd7f0ae7be32f77a7c14fea7cdbbebe34ea6ad0ec368d5ddd8b13",
                "main-workspace/translations-models/ae5f53d2-59ec-4aad-944d-999e50d6a65c.bin",
            ),
        ],
        "en-zh" => vec![
            bergamot(
                "model.enzh.intgemm.alphas.bin",
                43849787,
                "4e5accc141373565ddc8fa1565bceaa8d0c3482a82cab8131c719ebcc6c2157c",
                "main-workspace/translations-models/a7ff7d5e-e67e-406c-a34b-a7edea35b10e.bin",
            ),
            bergamot(
                "srcvocab.enzh.spm",
                806952,
                "bd9b65504acc6d9726dd281f7defc2adb7c2c22d0688fe2f84697de25197c8c5",
                "main-workspace/translations-models/ea98c52c-58dc-45d5-af23-38f2b029d020.spm",
            ),
            bergamot(
                "trgvocab.enzh.spm",
                772004,
                "aded6993c36e440284d11cec3f6b8aef9c0e43188a772d80be342a713adf223d",
                "main-workspace/translations-models/bddbda68-d4d2-4317-a0a1-119caa47525e.spm",
            ),
            bergamot(
                "lex.50.50.enzh.s2t.bin",
                6506248,
                "4a5e5827788060f1d718a8132b69440929387514a045796e9b77f935db68c055",
                "main-workspace/translations-models/da8fccc0-31df-4665-9703-96d36606e019.bin",
            ),
        ],
        "zh-ja" => vec![
            marian(
                "encoder_model.onnx",
                52721400,
                "0ae23e85491a4a0d39c51924c2471a3748815ae8c73c7c464b6a6f5b70c41d30",
            ),
            marian(
                "decoder_model.onnx",
                92838759,
                "cc17887163831b3f8b53cf83a6505b79bd9ece606c6409b7e390c0c904523b1b",
            ),
            sp("source.spm", ZH_SP),
            sp("target.spm", JA_SP),
        ],
        "ja-zh" => vec![
            marian(
                "encoder_model.onnx",
                52721400,
                "53947d449e874d9bebbb4ab82c95f2617438af46a94f5c7bf17805a24ada7f5a",
            ),
            marian(
                "decoder_model.onnx",
                92841154,
                "209264b3d7b43e19ee479d13305f69a00732ac7effcd3ea75ba67425e2858c8b",
            ),
            sp("source.spm", JA_SP),
            sp("target.spm", ZH_SP),
        ],
        "yue-zh" => {
            let hash = "4383ac0c3c8e476de98ff979c2a3f069f8c4fb385e7860cf2d28da896cc477c7";
            let mut sources = hf(&format!("tencent/HY-MT1.5-1.8B-GGUF/resolve/0d49e6cb9e01f6c0896186fc3c6f261cac94f9dd/{HY_FILE}"), &hub_hosts);
            sources.push(format!("https://modelscope.cn/models/Tencent-Hunyuan/HY-MT1.5-1.8B-GGUF/resolve/master/{HY_FILE}"));
            sources.extend(hf(
                &format!("zanish-labs/HY-MT1.5-1.8B-GGUF/resolve/main/{HY_FILE}"),
                &hub_hosts[..2],
            ));
            sources.push(format!(
                "https://registry.ollama.ai/v2/Dreagonmon/hy-mt1.5/blobs/sha256:{hash}"
            ));
            vec![Asset {
                path: HY_FILE,
                size: 1133080512,
                hash,
                sources,
            }]
        }
        _ => Vec::new(),
    };
    let extra = std::fs::read(runtime.join("modules/translation-sources.json"))
        .ok()
        .and_then(|bytes| serde_json::from_slice::<Value>(&bytes).ok())
        .or_else(|| nowsub_state::get(state, "translation-sources"));
    if let Some(manifest) = extra {
        for model in &mut models {
            if let Some(urls) = manifest[format!("{direction}/{}", model.path)].as_array() {
                for url in urls.iter().filter_map(Value::as_str) {
                    if model.sources.len() == 12 {
                        break;
                    }
                    if url::Url::parse(url).is_ok_and(|url| {
                        url.scheme() == "https"
                            && url.username().is_empty()
                            && url.password().is_none()
                    }) && !model.sources.iter().any(|source| source == url)
                    {
                        model.sources.push(url.to_owned());
                    }
                }
            }
        }
    }
    models
}

pub fn cantonese_engine() -> Asset {
    asset(LLAMA_ARCHIVE, 25413702, "53cc9a5e7a796398a86b0665ff07a360735ad070ee13e4fdd69f68950ff1b44c",
        &["https://github.com/ggml-org/llama.cpp/releases/download/b12843/llama-b12843-bin-win-cpu-x64.zip"])
}
