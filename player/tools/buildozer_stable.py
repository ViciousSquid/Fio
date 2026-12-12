"""Run buildozer, choosing only stable Android build-tools.

buildozer 1.6.0 installs the newest build-tools that sdkmanager lists. A
release candidate is listed as build-tools;38.0.0-rc1; buildozer normalises
that to 38.0.0rc1, asks sdkmanager for a package of that name, which does not
exist, and stops ("Aidl not found"). Release candidates are left out here;
everything else is buildozer's own command line.

    python tools/buildozer_stable.py -v android debug
"""

import sys

from buildozer.scripts.client import main
from buildozer.targets import android

_list_build_tools = android.TargetAndroid._android_list_build_tools_versions


def _stable_build_tools(self):
    return [v for v in _list_build_tools(self) if not v.is_prerelease]


android.TargetAndroid._android_list_build_tools_versions = _stable_build_tools

if __name__ == '__main__':
    sys.exit(main())
