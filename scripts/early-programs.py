#!/usr/bin/env python3
"""The graphics programs Iris has macOS build early on its first start (gpui/brain/early-programs.txt).

  scripts/early-programs.py fresh                    is the list made for today's MLX, model code and weights?
  scripts/early-programs.py check  <models> [model]  does every program MLX asks for on this Mac come from the list?
  scripts/early-programs.py record <models>          write the list again (about 5 minutes)

`fresh` needs no model and no graphics chip: gpui/brain/build.sh asks it at every build and a release
build stops when the answer is no, and IrisCoreTests asks the same. When it says no: build the helper
(gpui/brain/build.sh), then `record`, then `check`, and commit the list with the change that moved it. When MLX
still asks for the same programs, the new list differs from the old one only in the line that says what moved.
Never change that line by hand: `check` speaks for this Mac's chip alone, and only `record` asks as every chip.

What `fresh` can't see is Iris's own engine code. When that does something new to a model, like putting a
trained add-on on top of its weights, run `check` with the add-on in <models>, and `record` if it says missing.

`check` and `record` run a copy of the helper just built, with a small library beside it that writes
down what macOS is asked to build, so nothing in MLX or Iris is changed for it. `record` does that for every
chip MLX picks programs by, on this one Mac: MLX takes the chip's name from MLX_METAL_GPU_ARCH. It
needs an M5 or later on macOS 26.2 or later, since only those ask for the newest chips' programs.
<models> is a folder with Best, Fast and Tiny laid out as Hugging Face's cache. Give it a copy
(`cp -cR ~/.cache/huggingface/hub <folder>`), never the folder the installed Iris uses."""
import collections, glob, hashlib, json, os, platform, plistlib, re, shutil, subprocess, sys, tempfile, threading

ROOT = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
BRAIN = f"{ROOT}/gpui/brain"
LIST = f"{BRAIN}/early-programs.txt"
MODELS = ["best", "fast", "tiny"]
# Every chip Apple has put in a Mac, as Metal names it: M1 to M5, plain, Pro, Max and Ultra.
CHIPS = [g + k for g in ("g13", "g14", "g15", "g16", "g17") for k in "gscd" if g + k not in ("g16d", "g17d")]
# How MLX picks the language version and options (device.cpp). EarlyPrograms.swift does the same.
VERSIONS = "macOS 27 (4<<16)+1 macOS 26 4_0 macOS 15 3_2 else 3_1"
OPTIONS = {"mathFloatingPointFunctions": "MTLMathFloatingPointFunctionsFast", "preserveInvariance": "0",
           "optimizationLevel": "MTLLibraryOptimizationLevelDefault", "libraryType": "MTLLibraryTypeExecutable",
           "installName": "<null>", "compileSymbolVisibility": "0", "allowReferencingUndefinedSymbols": "0",
           "maxTotalThreadsPerThreadgroup": "0", "preprocessorMacros": ""}

FIXES = ["hey can u send me the report by tmrw, i dont have acces to it yet and the client are asking",
         "Thanks for sending this over. I will take a look tomorrow morning and get back to you.",
         "Hi team, i wanted to give a update on the migration we have been doing since last week. The database part are "
         "mostly done but there is still two tables which has not been moved becuase of the foreign keys. We seen some "
         "slow queries on monday after the switch, and we have found that a index was missing. She add it on tuesday and "
         "the numbers is back to normal now, so nobody need to do anything for this one."]
TONE = {"id": "professional", "label": "Professional", "instruction": "Sound clear and professional, like a capable colleague."}

WATCHER = r"""
#import <Metal/Metal.h>
#import <objc/runtime.h>
#import <stdatomic.h>
static IMP before; static atomic_int count; static NSString *folder;
static id asked(id device, SEL s, NSString *source, MTLCompileOptions *options, NSError **error) {
  if (![source hasPrefix:@"// Iris early"]) {
    NSString *file = [folder stringByAppendingFormat:@"%04d", atomic_fetch_add(&count, 1)];
    [options.debugDescription writeToFile:[file stringByAppendingString:@".options"] atomically:NO encoding:NSUTF8StringEncoding error:nil];
    [[source dataUsingEncoding:NSISOLatin1StringEncoding] writeToFile:[file stringByAppendingString:@".metal"] atomically:NO];
  }
  return ((id(*)(id, SEL, NSString *, MTLCompileOptions *, NSError **))before)(device, s, source, options, error);
}
__attribute__((constructor)) static void start(void) {
  folder = NSProcessInfo.processInfo.environment[@"EARLY_PROGRAMS_WATCH"];
  Class c = object_getClass(MTLCreateSystemDefaultDevice());
  SEL s = @selector(newLibraryWithSource:options:error:);
  Method m = class_getInstanceMethod(c, s);
  before = method_getImplementation(m);
  class_replaceMethod(c, s, (IMP)asked, method_getTypeEncoding(m));
}
"""


def read(path):
    with open(path, encoding="utf-8") as f:
        return f.read()


def weights():
    """Each model's name and the commit its weights are pinned to, and any other commit or file hash the
    engine names: an add-on for a model is weights too. Engine+Eval.swift is only on some Macs."""
    files = sorted(f for f in glob.glob(f"{ROOT}/Sources/IrisEngine/*.swift") if not f.endswith("/Engine+Eval.swift"))
    code = "\n".join(read(f) for f in files)
    models = re.findall(r'ModelConfiguration\(\s*id: "([^"]+)",\s*revision: "([0-9a-f]{40})"', code)
    known = {pin for _, pin in models}
    return models + [("other", pin) for pin in re.findall(r'"([0-9a-f]{40}|[0-9a-f]{64})"', code) if pin not in known]


def stamp():
    """What decides which programs are asked for: MLX, the models' code (and how it's built), the weights."""
    pins = json.loads(read(f"{BRAIN}/Package.resolved"))["pins"]
    mlx = next(p["state"]["revision"] for p in pins if p["identity"] == "mlx-swift")
    code = hashlib.sha256()
    for folder in ("MLXLMCommon", "MLXLLM", "MLXVLM"):
        for at, inside, files in os.walk(f"{ROOT}/Vendor/mlx-swift-lm/Libraries/{folder}"):
            inside.sort()
            for name in sorted(f for f in files if f.endswith(".swift")):
                code.update(os.path.relpath(f"{at}/{name}", ROOT).encode() + b"\0" + open(f"{at}/{name}", "rb").read())
    return [f"mlx {mlx}", f"code {code.hexdigest()}"] + [f"weights {n} {r}" for n, r in weights()]


def fresh():
    lines = read(LIST).split("\nlist ", 1)[0].splitlines()
    have = [l for l in lines if l.split(" ")[0] in ("mlx", "code", "weights")]
    moved = sorted({l.split(" ")[0] for l in set(have) ^ set(stamp())})
    if not moved:
        return True
    what = {"mlx": "MLX's version", "code": "the models' code (Vendor/mlx-swift-lm)", "weights": "a model's weights"}
    print("gpui/brain/early-programs.txt is out of date: " + ", ".join(what[m] for m in moved) + " changed since it was made. "
          "First starts are slower until it's made again: scripts/early-programs.py says how.", file=sys.stderr)
    return False


def same_versions():
    """MLX chooses the language version by macOS, and this Mac only shows its own: read the rest from its code."""
    path = f"{BRAIN}/.build/xcode/SourcePackages/checkouts/mlx-swift/Source/Cmlx/mlx/mlx/backend/metal/device.cpp"
    rule = re.search(r"auto get_metal_version\(\) \{(.*?)\n\}\n", read(path), re.S)[1]
    found = " ".join(re.findall(r"macOS \d+(?:\.\d+)?|\(4 << 16\) \+ 1|LanguageVersion\d_\d(?=;)|else(?= \{)", rule))
    return found.replace("(4 << 16) + 1", "(4<<16)+1").replace("LanguageVersion", "") == VERSIONS


class Watched:
    """A copy of the helper that writes down what macOS is asked to build, as an app of its own: macOS keeps
    programs per app, so it starts with none, and what it leaves is thrown away. With `early`, it has the list."""

    def __init__(self, folder, models, early=False):
        self.folder, self.models, self.id = folder, os.path.abspath(models), f"local.iris.programs.{os.getpid()}"
        built, inside = f"{BRAIN}/.build/xcode/Build/Products/Release", f"{folder}/Watched.app/Contents"
        os.makedirs(f"{inside}/MacOS")
        os.makedirs(f"{inside}/Resources")
        shutil.copy2(f"{built}/iris-brain", f"{inside}/MacOS")
        for bundle in glob.glob(f"{built}/*.bundle"):
            shutil.copytree(bundle, f"{inside}/Resources/{os.path.basename(bundle)}")
        if early:
            shutil.copy2(LIST, f"{inside}/Resources")
        with open(f"{inside}/Info.plist", "wb") as f:
            plistlib.dump({"CFBundleIdentifier": self.id, "CFBundleExecutable": "iris-brain", "CFBundlePackageType": "APPL"}, f)
        with open(f"{folder}/watch.m", "w") as f:
            f.write(WATCHER)
        subprocess.run(["clang", "-fobjc-arc", "-dynamiclib", "-framework", "Metal", "-framework", "Foundation",
                        "-o", f"{folder}/watch.dylib", f"{folder}/watch.m"], check=True)

    def __enter__(self):
        return self

    def __exit__(self, *_):
        kept = subprocess.check_output(["getconf", "DARWIN_USER_CACHE_DIR"], text=True).strip()
        shutil.rmtree(f"{kept}/{self.id}", ignore_errors=True)

    def run(self, model, chip=None, tables=("",)):
        """Uses one model as the app does. What macOS was asked to build, in order: (options, source)."""
        asked = f"{self.folder}/asked"
        os.mkdir(asked)
        for table in tables:
            env = {**os.environ, "HF_HUB_CACHE": self.models, "HF_HUB_OFFLINE": "1", "IRIS_HOME": f"{self.folder}/home",
                   "DYLD_INSERT_LIBRARIES": f"{self.folder}/watch.dylib", "EARLY_PROGRAMS_WATCH": f"{asked}/{table}"}
            if chip:
                env["MLX_METAL_GPU_ARCH"] = f"applegpu_{chip}"
            if table:
                env["IRIS_WORD_TABLE_ON_DISK"] = table
            use(f"{self.folder}/Watched.app/Contents/MacOS/iris-brain", env, model)
        found = [(options(read(f"{f[:-6]}.options")), open(f, "rb").read()) for f in sorted(glob.glob(f"{asked}/*.metal"))]
        shutil.rmtree(asked)
        return found


def options(text):
    """What a program was asked for with: math mode, logging, and everything Metal says about it, to compare."""
    text = text.split("\n", 1)[1]
    said = dict(re.findall(r"^ *(\w+)(?: =|:) *(.*?) *$", text, re.M))
    for name, usual in OPTIONS.items():
        if said.get(name, usual) != usual:
            sys.exit(f"MLX now asks with {name} = {said[name]}. EarlyPrograms.swift has to ask the same way first.")
    return ["MTLMathModeSafe", "MTLMathModeRelaxed", "MTLMathModeFast"].index(said["mathMode"]), said["enableLogging"] == "1", text


def use(helper, env, model):
    helper = subprocess.Popen([helper], env=env, text=True, bufsize=1,
                              stdin=subprocess.PIPE, stdout=subprocess.PIPE, stderr=subprocess.DEVNULL)
    limit = threading.Timer(240, helper.kill)
    limit.start()

    def send(**what):
        helper.stdin.write(json.dumps(what) + "\n")

    def until(met):
        for line in helper.stdout:
            said = json.loads(line)
            if said.get("state") == "failed" or said["event"] == "failed":
                sys.exit(f"The helper couldn't use {model}: {line.strip()}")
            if met(said):
                return
        sys.exit(f"The helper went away while using {model}.")

    try:
        send(op="configure", model=model, idleMinutes=10, onboarded=True, lightMode=False)
        send(op="load", allowDownload=False)
        until(lambda s: s.get("state") == "ready")
        checks = [({"id": "fix", "label": "Fix", "instruction": ""}, t) for t in FIXES] + [(TONE, t) for t in FIXES[:2]]
        for number, (mode, text) in enumerate(checks, 1):
            send(op="check", id=number, text=text, mode=mode, retry=False, background=False, glossary=[], styleRules=[])
            until(lambda s: s["event"] == "finished" and s["id"] == number)
    finally:
        limit.cancel()
        helper.stdin.close()
        helper.wait(20)


def pieces(sources):
    """Cuts sources into the pieces they share: at blank lines, keeping together what always follows one another."""
    cut = [re.split(rb"(?<=\n)(?=\n)", s) for s in sources]
    after, before = {}, {}
    for s in cut:
        for a, b in zip([None] + s, s + [None]):
            after.setdefault(a, set()).add(b)
            before.setdefault(b, set()).add(a)
    numbers, recipes = {}, []
    for s in cut:
        joined = []
        for x in s:
            if joined and len(after[joined[-1][-1]]) == 1 and len(before[x]) == 1:
                joined[-1].append(x)
            else:
                joined.append([x])
        recipes.append([numbers.setdefault(b"".join(j), len(numbers)) for j in joined])
    return list(numbers), recipes


def record(models):
    mac = [int(n) for n in platform.mac_ver()[0].split(".")][:2]
    if mac < [26, 2] or not re.search(r"M([5-9]|\d\d)", subprocess.check_output(["sysctl", "-n", "machdep.cpu.brand_string"], text=True)):
        sys.exit("Recording needs an M5 or later on macOS 26.2 or later.")
    if not same_versions():
        sys.exit("MLX picks the language version another way now. Do the same in EarlyPrograms.swift, then in VERSIONS here.")
    programs, lists, logs = {}, [], set()
    with tempfile.TemporaryDirectory() as folder, Watched(folder, models) as helper:
        for model in MODELS:
            # Gemma keeps its word table in memory on a roomy Mac and reads it from the file on others.
            tables = ("off", "on") if model == "best" else ("",)
            for chip in CHIPS:
                asked = list(dict.fromkeys((math, logging, source) for (math, logging, _), source in helper.run(model, chip, tables)))
                logs |= {logging for _, logging, _ in asked}
                wanted = [programs.setdefault((math, source), len(programs)) for math, _, source in asked]
                # The programs for the newest chips' own matrix units need macOS 26.2; MLX asks for others before that.
                oldest = "26.2" if any(b"_nax_" in source for _, _, source in asked) else "15.0"
                name = hashlib.sha256(repr([(m, l, hashlib.sha256(s).hexdigest()) for m, l, s in asked]).encode()).hexdigest()[:16]
                lists.append(f"list {model} {chip} {oldest} {name} {' '.join(map(str, wanted))}")
                print(f"{model} on {chip}: {len(wanted)} programs", flush=True)
    if len(logs) != 1:
        sys.exit("Some programs can log and some can't, which the list can't say.")
    parts, recipes = pieces([source for _, source in programs])
    with open(LIST, "wb") as f:
        head = ["The graphics programs Iris has macOS build early on its first start, as MLX asks for them.",
                "Made by scripts/early-programs.py, which says when and how to make it again. Not edited by hand.", ""]
        f.write("\n".join(head + stamp() + [f"logging {'yes' if logs == {True} else 'no'}"] + lists
                          + [f"program {math} {' '.join(map(str, r))}" for (math, _), r in zip(programs, recipes)] + [""]).encode())
        for p in parts:
            f.write(b"part %d\n%s\n" % (len(p), p))
    print(f"{len(programs)} programs in {len(parts)} pieces, {os.path.getsize(LIST) // 1024} KB")


def listed(model, chip):
    """The programs the list has for one model on one chip, read the way EarlyPrograms.swift does."""
    data, at, recipes, parts, wanted = open(LIST, "rb").read(), 0, [], [], None
    while at < len(data):
        end = data.index(b"\n", at)
        words, at = data[at:end].decode().split(), end + 1
        if words[:1] == ["list"] and words[1:3] == [model, chip]:
            wanted = [int(w) for w in words[5:]]
        elif words[:1] == ["program"]:
            recipes.append([int(w) for w in words[1:]])
        elif words[:1] == ["part"]:
            parts.append(data[at:at + int(words[1])])
            at += int(words[1])
    if wanted is None:
        sys.exit(f"The list has nothing for {model} on {chip}.")
    return {b"".join(parts[p] for p in recipes[w][1:]) for w in wanted}


def check(models, only=None):
    """A first start with the list in place: MLX must ask only for programs the list had built just before, in the same words."""
    name = subprocess.run(["swift", "-e", "import Metal; print(MTLCreateSystemDefaultDevice()!.architecture.name)"],
                          capture_output=True, text=True, check=True).stdout.strip()
    chip, good = name.split("_")[-1], fresh() and same_versions()
    for model in [only] if only else MODELS:
        with tempfile.TemporaryDirectory() as folder, Watched(folder, models, early=True) as helper:
            asked, have = helper.run(model), listed(model, chip)
        times = collections.Counter(source for _, source in asked)
        ways = collections.Counter(source for _, source in set(asked))
        missing, other = [s for s in times if s not in have], [s for s in ways if ways[s] > 1]
        print(f"{model} on {chip}: {sum(times[s] > 1 for s in have)} programs built early and then used, {len(missing)} missing from the list, "
              f"{len(other)} asked for in another way than MLX does, {sum(times[s] == 1 for s in have)} built for nothing")
        good = good and not missing and not other
    return good


if __name__ == "__main__":
    words = sys.argv[1:]
    if words == ["fresh"]:
        sys.exit(not fresh())
    if len(words) == 2 and words[0] == "record":
        sys.exit(record(words[1]))
    if len(words) in (2, 3) and words[0] == "check":
        sys.exit(not check(*words[1:]))
    sys.exit(__doc__)
