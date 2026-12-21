package cl.sospechoso.app

import android.app.Notification
import android.app.NotificationChannel
import android.app.NotificationManager
import android.content.Context
import android.media.AudioAttributes
import android.media.RingtoneManager
import android.os.Build

/**
 * Canales de notificación: la persona elige en los ajustes del sistema cómo
 * suena cada uno.
 *
 * Ninguno se salta el No molestar ni usa el sonido de alarma: si alguien
 * quiere que Urgencias suene igual, lo activa en los ajustes del canal (la
 * web abre esa pantalla con el comando abrir_ajustes).
 */
object Canales {
  const val URGENCIAS = "urgencias"
  const val BARRIO = "barrio"
  const val SIRENA = "sirena"

  /** El que usa el plugin de notificaciones cuando no se le indica canal. */
  const val OTROS = "default"

  private class Canal(
    val id: String,
    val nombre: Int,
    val descripcion: Int,
    val importancia: Int,
    val vibracion: LongArray?
  )

  private val TODOS = listOf(
    Canal(URGENCIAS, R.string.canal_urgencias, R.string.canal_urgencias_desc, NotificationManager.IMPORTANCE_HIGH, longArrayOf(0, 450, 200, 450)),
    Canal(BARRIO, R.string.canal_barrio, R.string.canal_barrio_desc, NotificationManager.IMPORTANCE_DEFAULT, null),
    Canal(SIRENA, R.string.canal_sirena, R.string.canal_sirena_desc, NotificationManager.IMPORTANCE_HIGH, longArrayOf(0, 700, 300, 700, 300, 700)),
    Canal(OTROS, R.string.canal_otros, R.string.canal_otros_desc, NotificationManager.IMPORTANCE_DEFAULT, null)
  )

  fun existe(id: String?): Boolean = TODOS.any { it.id == id }

  /**
   * Crea los canales o, si ya existen, les repone nombre y descripción (lo
   * único que Android deja cambiar después). Se puede llamar las veces que sea.
   */
  fun crear(contexto: Context) {
    if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.O) {
      val gestor = contexto.getSystemService(NotificationManager::class.java) ?: return
      val audio = AudioAttributes.Builder()
        .setContentType(AudioAttributes.CONTENT_TYPE_SONIFICATION)
        .setUsage(AudioAttributes.USAGE_NOTIFICATION)
        .build()
      val sonido = RingtoneManager.getDefaultUri(RingtoneManager.TYPE_NOTIFICATION)
      for (c in TODOS) {
        val canal = NotificationChannel(c.id, contexto.getString(c.nombre), c.importancia)
        canal.description = contexto.getString(c.descripcion)
        canal.setSound(sonido, audio)
        // En la pantalla bloqueada se ve que hay un aviso, no lo que dice.
        canal.lockscreenVisibility = Notification.VISIBILITY_PRIVATE
        if (c.vibracion != null) {
          canal.enableVibration(true)
          canal.vibrationPattern = c.vibracion
        }
        gestor.createNotificationChannel(canal)
      }
    }
  }
}
