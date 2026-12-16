package com.kodosi.mobile.dosi

import android.service.quicksettings.Tile
import android.service.quicksettings.TileService
import com.kodosi.mobile.KodosiApplication

class DosiTalkTile : TileService() {
    override fun onStartListening() = show()

    override fun onClick() {
        if (DosiTalkService.talks) {
            (application as KodosiApplication).model.dosiTalk.end()
            show()
        } else {
            startActivityAndCollapse(DosiTalkStartActivity.pending(this))
        }
    }

    private fun show() {
        val tile = qsTile ?: return
        tile.state = when {
            DosiTalkService.talks -> Tile.STATE_ACTIVE
            (application as KodosiApplication).model.dosiTalk.available -> Tile.STATE_INACTIVE
            else -> Tile.STATE_UNAVAILABLE
        }
        tile.updateTile()
    }
}
