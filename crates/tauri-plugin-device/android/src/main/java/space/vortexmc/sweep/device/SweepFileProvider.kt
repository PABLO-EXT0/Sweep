package space.vortexmc.sweep.device

import androidx.core.content.FileProvider

/** A class of its own, so it does not collide with the app's FileProvider in the manifest. */
class SweepFileProvider : FileProvider()
