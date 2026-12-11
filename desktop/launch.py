"""Start Timelapse Studio. Also the PyInstaller entry point of both executables
(TimelapseStudio = GUI without a console, tlstudio = console)."""
import multiprocessing
import sys

if __name__ == "__main__":
    multiprocessing.freeze_support()
    from timelapse_studio.__main__ import main
    sys.exit(main())
