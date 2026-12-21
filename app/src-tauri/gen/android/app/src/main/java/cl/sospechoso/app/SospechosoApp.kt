package cl.sospechoso.app

import android.app.Application

/**
 * Crea los canales de notificación antes que cualquier otra cosa. Así existen
 * cuando llega una alerta con la app cerrada (ServicioPush) y el canal
 * "default" del plugin de notificaciones nace con nuestro sonido, no con el de
 * alarma (Android no deja cambiar el sonido de un canal ya creado).
 */
class SospechosoApp : Application() {
  override fun onCreate() {
    super.onCreate()
    Canales.crear(this)
  }
}
