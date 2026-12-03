//! OpenAI-маршрутизация моделей: алиасы → провайдер и реальная модель (SPEC §9).

/// Маршрут запроса: на какого провайдера идти и какую модель подставлять.
#[derive(Debug, Clone)]
pub struct Route {
    /// Желаемый провайдер: `deepseek`, `zai` или `any` (умный выбор).
    pub provider: &'static str,
    /// Модель для zai.
    pub zai_model: &'static str,
    /// Модель для deepseek.
    pub ds_model: &'static str,
    /// true — предпочесть rich DeepSeek (алиасы deepseek/reasoner).
    pub want_deepseek: bool,
}

impl Route {
    /// Реальная upstream-модель для провайдера выбранного ключа.
    pub fn upstream_model(&self, key_provider: &str) -> &'static str {
        if key_provider == "deepseek" {
            self.ds_model
        } else {
            self.zai_model
        }
    }
}

/// Таблица алиасов SPEC §9. Неизвестный алиас → None → 400 bad_model.
pub fn route(model: &str) -> Option<Route> {
    match model.trim() {
        "deepseek" => Some(Route {
            provider: "deepseek",
            zai_model: "glm-4.7",
            ds_model: "deepseek-chat",
            want_deepseek: true,
        }),
        "deepseek-reasoner" => Some(Route {
            provider: "deepseek",
            zai_model: "glm-4.7",
            ds_model: "deepseek-reasoner",
            want_deepseek: true,
        }),
        "glm" => Some(Route {
            provider: "zai",
            zai_model: "glm-4.7",
            ds_model: "deepseek-chat",
            want_deepseek: false,
        }),
        "glm-flash" => Some(Route {
            provider: "zai",
            zai_model: "glm-4.7-flash",
            ds_model: "deepseek-chat",
            want_deepseek: false,
        }),
        // smart: сначала zai free, потом deepseek rich — policy::pick сам
        // отдаёт free раньше rich, поэтому просто «любой живой».
        "smart" => Some(Route {
            provider: "any",
            zai_model: "glm-4.7-flash",
            ds_model: "deepseek-chat",
            want_deepseek: false,
        }),
        _ => None,
    }
}

/// Список публичных алиасов для GET /v1/models.
pub const ALIASES: [&str; 5] = ["deepseek", "deepseek-reasoner", "glm", "glm-flash", "smart"];

/// URL chat/completions у провайдера. У zai базовый хост берётся из ключа;
/// если хост уже содержит схему (http(s)://), она сохраняется (моки в тестах).
pub fn chat_url(provider: &str, host: &str) -> String {
    match provider {
        "deepseek" => "https://api.deepseek.com/chat/completions".into(),
        _ => {
            let base = if host.contains("://") {
                host.trim_end_matches('/').to_string()
            } else {
                format!("https://{host}")
            };
            format!("{base}/api/paas/v4/chat/completions")
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn known_aliases_route() {
        let r = route("glm-flash").unwrap();
        assert_eq!(r.provider, "zai");
        assert_eq!(r.upstream_model("zai"), "glm-4.7-flash");

        let r = route("deepseek-reasoner").unwrap();
        assert!(r.want_deepseek);
        assert_eq!(r.upstream_model("deepseek"), "deepseek-reasoner");

        let r = route(" smart ").unwrap();
        assert_eq!(r.provider, "any");
        assert_eq!(r.upstream_model("zai"), "glm-4.7-flash");
        assert_eq!(r.upstream_model("deepseek"), "deepseek-chat");
    }

    #[test]
    fn unknown_model_is_none() {
        assert!(route("gpt-5-turbo").is_none());
        assert!(route("").is_none());
    }
}
