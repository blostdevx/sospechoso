//! Motor opcional con la API de Claude (SDK oficial `anthropic`).
//!
//! Solo recibe el texto del aviso, nunca la ubicación ni la identidad.

use crate::indicaciones::{SISTEMA, Salida, pedido};
use anthropic::Client;
use anthropic::types::beta::messages::{BetaFallbacksParam, BetaMessageParam, MessageCreateParams};
use sospechoso_core::Categoria;

pub struct Claude {
    client: Client,
    modelo: String,
}

impl Claude {
    pub fn desde_entorno() -> anthropic::Result<Claude> {
        let client = Client::from_env()?;
        let modelo = std::env::var("SOSPECHOSO_MODELO").unwrap_or_else(|_| "claude-opus-5-5".to_string());
        Ok(Claude { client, modelo })
    }

    pub async fn ordenar(&self, texto: &str, sugerida: Option<Categoria>) -> Result<(Categoria, String, bool), String> {
        let params = MessageCreateParams::new(self.modelo.as_str(), [BetaMessageParam::user(pedido(texto, sugerida))], 1024)
            .system(SISTEMA)
            .add_beta("server-side-fallback-2026-07-01")
            .fallbacks(BetaFallbacksParam::Default)
            .output_config(
                anthropic::types::beta::messages::BetaOutputConfig::new()
                    .effort(anthropic::types::beta::messages::BetaEffortLevel::Low)
                    .format(anthropic::types::beta::messages::BetaJsonOutputFormat::for_type::<Salida>()),
            );
        let mensaje = self.client.beta().messages().create(params).await.map_err(|e| e.to_string())?;
        mensaje.parse_output::<Salida>().map_err(|e| e.to_string())?.resolver(sugerida)
    }
}
