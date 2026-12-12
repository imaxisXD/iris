import IrisTearModels
import TearHost

serveTests([
    AnyTearTest(StreamRestoreModel()),
    AnyTearTest(StreamDeltaModel()),
    AnyTearTest(UTF8StreamModel()),
    AnyTearTest(SnapshotCacheModel()),
    AnyTearTest(FixStreamModel()),
])
