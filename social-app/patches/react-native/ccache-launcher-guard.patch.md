## ReactNative-application.cmake / src/main/jni/CMakeLists.txt Patch - Skip RN's ccache wrapper when a compiler launcher is already set

Our Android CI sets `CMAKE_C_COMPILER_LAUNCHER=ccache` and
`CMAKE_CXX_COMPILER_LAUNCHER=ccache` in the job environment so that every
CMake target gets ccache, including Hermes and the Expo/app C++ modules that
never configured it themselves. CMake reads those variables from the
environment at configure time, so no Gradle or CMake plumbing is needed.

React Native has its own ccache support, independent of the launchers. Both
`ReactNative-application.cmake` (the app build) and `src/main/jni/CMakeLists.txt`
(the ReactAndroid build) call `find_program(CCACHE_FOUND ccache)` and then set
`RULE_LAUNCH_COMPILE`/`RULE_LAUNCH_LINK` to `ccache` globally. With the
launcher variables also set, the same compile command is wrapped twice:
`ccache ccache clang++ ...`. The inner ccache hits the cache and the outer
ccache then stores the (already cached) result as a new object, so every object
is kept twice. That halves the effective cache capacity and adds a second
cache lookup to every compile.

**The fix**: only let React Native set its `RULE_LAUNCH_*` wrapper when no
compiler launcher is configured. When CI's `CMAKE_*_COMPILER_LAUNCHER` is
present, RN skips its block and CMake applies the launcher to each rule once.
Local builds that do not export the variables keep the old behaviour: the RN
block still finds ccache on PATH and enables it exactly as before.

The guard, applied to the same block in both files:

```cmake
if(CCACHE_FOUND AND NOT CMAKE_C_COMPILER_LAUNCHER AND NOT CMAKE_CXX_COMPILER_LAUNCHER)
```
