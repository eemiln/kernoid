// SPDX-License-Identifier: MIT
// Builds kernoid's native library into the app (KPR 0008, 21).
import 'package:kernoid_bridge/build.dart';

void main(List<String> args) => buildRustLibrary(args, crate: '../kernoid_bridge/rust', library: 'kernoid_bridge');
