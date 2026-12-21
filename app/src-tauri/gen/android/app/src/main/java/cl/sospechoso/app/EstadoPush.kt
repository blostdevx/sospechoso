package cl.sospechoso.app

import android.content.Context
import android.content.SharedPreferences
import app.tauri.plugin.JSObject

/**
 * Lo que la app sabe de su registro en UnifiedPush. El endpoint y las claves
 * los entrega la distribuidora (ServicioPush) y la web los manda al servidor.
 * Las claves privadas para descifrar las guarda la librería, no nosotros.
 */
internal object EstadoPush {
  private fun prefs(contexto: Context): SharedPreferences =
    contexto.getSharedPreferences("sospechoso_push", Context.MODE_PRIVATE)

  fun activo(contexto: Context): Boolean = prefs(contexto).getBoolean("activo", false)

  fun vapid(contexto: Context): String? = prefs(contexto).getString("vapid", null)

  fun activar(contexto: Context, vapid: String?) {
    prefs(contexto).edit().putBoolean("activo", true).putString("vapid", vapid).apply()
  }

  fun desactivar(contexto: Context) {
    prefs(contexto).edit().clear().apply()
  }

  fun guardarEndpoint(contexto: Context, url: String, p256dh: String?, auth: String?, temporal: Boolean) {
    prefs(contexto).edit()
      .putString("endpoint", url)
      .putString("p256dh", p256dh)
      .putString("auth", auth)
      .putBoolean("temporal", temporal)
      .remove("fallo")
      .apply()
  }

  fun guardarFallo(contexto: Context, motivo: String) {
    prefs(contexto).edit().putString("fallo", motivo).apply()
  }

  fun olvidarEndpoint(contexto: Context) {
    prefs(contexto).edit().remove("endpoint").remove("p256dh").remove("auth").remove("temporal").apply()
  }

  fun comoJson(contexto: Context): JSObject {
    val p = prefs(contexto)
    val r = JSObject()
    r.put("activo", p.getBoolean("activo", false))
    r.put("endpoint", p.getString("endpoint", null))
    r.put("p256dh", p.getString("p256dh", null))
    r.put("auth", p.getString("auth", null))
    r.put("temporal", p.getBoolean("temporal", false))
    r.put("fallo", p.getString("fallo", null))
    return r
  }
}
