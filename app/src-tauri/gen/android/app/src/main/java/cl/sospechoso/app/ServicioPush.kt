package cl.sospechoso.app

import android.Manifest
import android.annotation.SuppressLint
import android.app.PendingIntent
import android.content.pm.PackageManager
import android.os.Build
import androidx.core.app.NotificationCompat
import androidx.core.app.NotificationManagerCompat
import androidx.core.content.ContextCompat
import androidx.lifecycle.Lifecycle
import androidx.lifecycle.ProcessLifecycleOwner
import org.json.JSONObject
import org.unifiedpush.android.connector.FailedReason
import org.unifiedpush.android.connector.PushService
import org.unifiedpush.android.connector.data.PushEndpoint
import org.unifiedpush.android.connector.data.PushMessage

/**
 * Alertas con la app cerrada, por UnifiedPush: sin Google Play Services. La
 * distribuidora (ntfy u otra) entrega el mensaje; viene cifrado con Web Push
 * (RFC 8291) y solo este teléfono lo puede leer.
 *
 * El mensaje es un JSON: {"titulo": "...", "cuerpo": "...", "canal":
 * "urgencias" | "barrio" | "sirena", "id": "..."} (también acepta "title" y
 * "body"). Ver app/README.md.
 */
class ServicioPush : PushService() {
  override fun onNewEndpoint(endpoint: PushEndpoint, instance: String) {
    val claves = endpoint.pubKeySet
    EstadoPush.guardarEndpoint(this, endpoint.url, claves?.pubKey, claves?.auth, endpoint.temporary)
    NativoPlugin.avisarWeb("push")
  }

  override fun onRegistrationFailed(reason: FailedReason, instance: String) {
    EstadoPush.guardarFallo(this, reason.name)
    NativoPlugin.avisarWeb("push")
  }

  override fun onUnregistered(instance: String) {
    EstadoPush.olvidarEndpoint(this)
    NativoPlugin.avisarWeb("push")
  }

  override fun onMessage(message: PushMessage, instance: String) {
    if (!message.decrypted) return
    val aviso = leer(String(message.content, Charsets.UTF_8)) ?: return
    // Con la app a la vista, la web ya lo muestra por su conexión en vivo.
    if (ProcessLifecycleOwner.get().lifecycle.currentState.isAtLeast(Lifecycle.State.RESUMED)) return
    mostrar(aviso)
  }

  private class Aviso(val titulo: String, val cuerpo: String, val canal: String, val id: Int)

  private fun leer(texto: String): Aviso? {
    return try {
      val j = JSONObject(texto)
      val titulo = j.optString("titulo", j.optString("title", "")).trim().take(120)
      val cuerpo = j.optString("cuerpo", j.optString("body", "")).trim().take(500)
      if (titulo.isEmpty()) return null
      val pedido = j.optString("canal", Canales.BARRIO)
      val canal = if (pedido == Canales.URGENCIAS || pedido == Canales.SIRENA) pedido else Canales.BARRIO
      Aviso(titulo, cuerpo, canal, j.optString("id", titulo + cuerpo).hashCode())
    } catch (e: Exception) {
      null
    }
  }

  @SuppressLint("MissingPermission")
  private fun mostrar(aviso: Aviso) {
    if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.TIRAMISU &&
      ContextCompat.checkSelfPermission(this, Manifest.permission.POST_NOTIFICATIONS) != PackageManager.PERMISSION_GRANTED
    ) return
    val abrir = packageManager.getLaunchIntentForPackage(packageName)?.let {
      PendingIntent.getActivity(this, 0, it, PendingIntent.FLAG_IMMUTABLE or PendingIntent.FLAG_UPDATE_CURRENT)
    }
    val urgente = aviso.canal != Canales.BARRIO
    val notificacion = NotificationCompat.Builder(this, aviso.canal)
      .setSmallIcon(R.drawable.ic_notificacion)
      .setContentTitle(aviso.titulo)
      .setContentText(aviso.cuerpo)
      .setStyle(NotificationCompat.BigTextStyle().bigText(aviso.cuerpo))
      // Antes de Android 8 no hay canales: la prioridad y el sonido van aquí.
      .setPriority(if (urgente) NotificationCompat.PRIORITY_HIGH else NotificationCompat.PRIORITY_DEFAULT)
      .setDefaults(NotificationCompat.DEFAULT_ALL)
      .setVisibility(NotificationCompat.VISIBILITY_PRIVATE)
      .setAutoCancel(true)
      .setContentIntent(abrir)
      .build()
    NotificationManagerCompat.from(this).notify(aviso.id, notificacion)
  }
}
