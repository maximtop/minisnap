# Developer entry points for the macOS app bundle.
#
# macOS ties the Screen Recording permission to the bundle's signature. An ad
# hoc signature changes with every build, so macOS asks for the permission
# again each time. These targets always sign with the same identity, and the
# permission survives a rebuild.
CODESIGN_IDENTITY ?= Developer ID Application: Maxim Topciu (WF967PV46P)
export CODESIGN_IDENTITY

.PHONY: build install

# Release build and signed target/bundle/minisnap.app.
build:
	./scripts/bundle-macos.sh

# Build, then replace /Applications/minisnap.app with the new bundle and
# launch it.
install: build
	./scripts/install-macos.sh
