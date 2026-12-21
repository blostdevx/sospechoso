package cl.sospechoso.app

import android.annotation.SuppressLint
import android.os.Build
import android.service.quicksettings.Tile
import android.service.quicksettings.TileService

/**
 * Mosaico «SOS SOSpechoso» de Ajustes rápidos: abre la app en la hoja SOS.
 * Con el teléfono bloqueado, primero pide desbloquear (para llamar al 133 sin
 * desbloquear está la llamada de emergencia del propio teléfono).
 */
class MosaicoSos : TileService() {
  override fun onStartListening() {
    super.onStartListening()
    val mosaico = qsTile ?: return
    mosaico.state = Tile.STATE_INACTIVE
    if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.Q) {
      mosaico.subtitle = getString(R.string.mosaico_detalle)
    }
    mosaico.updateTile()
  }

  override fun onClick() {
    super.onClick()
    if (isLocked) {
      unlockAndRun { abrir() }
    } else {
      abrir()
    }
  }

  @Suppress("DEPRECATION")
  @SuppressLint("StartActivityAndCollapseDeprecated")
  private fun abrir() {
    if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.UPSIDE_DOWN_CAKE) {
      startActivityAndCollapse(Acciones.pendiente(this, "sos"))
    } else {
      startActivityAndCollapse(Acciones.intent(this, "sos"))
    }
  }
}
