//! What software is for, so that a long list of it can be read.
//!
//! Homebrew has no such groups. The names here cover most of what people install, by its public
//! statistics; words in Homebrew's own descriptions decide about the rest.

use Category::*;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum Category {
    Web,
    Data,
    Services,
    Languages,
    Development,
    Operations,
    Ai,
    Network,
    Media,
    Terminal,
    #[default]
    Other,
    Libraries,
    /// Came along with something else.
    Dependencies,
}

impl Category {
    /// In the order they are shown.
    pub const ALL: [Self; 13] = [
        Web,
        Data,
        Services,
        Languages,
        Development,
        Operations,
        Ai,
        Network,
        Media,
        Terminal,
        Other,
        Libraries,
        Dependencies,
    ];

    /// For the settings; never changes.
    pub fn id(self) -> &'static str {
        match self {
            Web => "web",
            Data => "data",
            Services => "services",
            Languages => "languages",
            Development => "development",
            Operations => "operations",
            Ai => "ai",
            Network => "network",
            Media => "media",
            Terminal => "terminal",
            Other => "other",
            Libraries => "libraries",
            Dependencies => "dependencies",
        }
    }

    pub fn title(self) -> String {
        match self {
            Web => msg!("Web 服务", "Web servers", "Serveurs web"),
            Data => msg!("数据库与缓存", "Databases and caches", "Bases de données et caches"),
            Services if cfg!(windows) => msg!("服务", "Servers", "Serveurs"),
            Services => msg!("其他服务", "Other services", "Autres services"),
            Languages => msg!("语言与运行环境", "Languages and runtimes", "Langages et environnements"),
            Development => msg!("开发工具", "Development tools", "Outils de développement"),
            Operations => msg!(
                "容器、云与运维",
                "Containers, cloud and operations",
                "Conteneurs, cloud et administration"
            ),
            Ai => msg!("AI 工具", "AI tools", "Outils d'IA"),
            Network => msg!("网络与安全", "Network and security", "Réseau et sécurité"),
            Media => msg!(
                "图像、音视频与文档",
                "Images, sound, video and documents",
                "Images, son, vidéo et documents"
            ),
            Terminal => msg!(
                "终端与命令行",
                "Terminal and command line",
                "Terminal et ligne de commande"
            ),
            Other => msg!("其他软件", "Other software", "Autres logiciels"),
            Libraries => msg!("程序库", "Libraries", "Bibliothèques"),
            Dependencies => msg!(
                "随其他软件一起安装的",
                "Installed along with other software",
                "Installés avec d'autres logiciels"
            ),
        }
    }

    /// Whether only its title is shown at first: nobody chose these for themselves.
    pub fn folded(self) -> bool {
        matches!(self, Libraries | Dependencies)
    }

    /// For a Homebrew formula, by its name without tap and `@version`.
    pub fn of_formula(name: &str, about: &str, service: bool) -> Self {
        let listed = NAMES.iter().find(|(_, names)| names.split(' ').any(|n| n == name));
        if let Some((category, _)) = listed {
            return *category;
        }
        if service {
            return Services;
        }
        if name.starts_with("lib") {
            return Libraries;
        }
        let words: Vec<String> = about
            .split(|c: char| !c.is_ascii_alphanumeric())
            .filter(|w| !w.is_empty())
            .map(str::to_ascii_lowercase)
            .collect();
        let about = format!(" {} ", words.join(" "));
        WORDS
            .iter()
            .find(|(_, words)| words.iter().any(|w| about.contains(&format!(" {w} "))))
            .map_or(Other, |(category, _)| *category)
    }
}

/// Homebrew formulae, without `@version`, where the description would not do.
#[rustfmt::skip]
const NAMES: &[(Category, &str)] = &[
    (
        Web,
        "caddy envoy frankenphp h2o haproxy httpd jetty lighttpd nginx nginx-full openresty tomcat traefik \
         varnish",
    ),
    (
        Data,
        "arangodb atlas cassandra clickhouse cockroach couchdb dbmate dolt dragonfly duckdb elasticsearch \
         elasticsearch-full etcd flyway influxdb iredis keydb liquibase litecli mariadb mariadb-connector-c \
         meilisearch memcached mongocli mongodb-community mongodb-database-tools mongodb-enterprise mongosh \
         msodbcsql18 mssql-tools18 mycli mysql mysql-client neo4j opensearch percona-server pgbackrest \
         pgbouncer pgcli pgvector postgis postgresql questdb redis redis-stack rqlite solr sqlcmd sqlite \
         tarantool timescaledb typesense usql valkey",
    ),
    (
        Services,
        "activemq alertmanager consul dnsmasq emqx grafana grafana-alloy home-assistant jenkins kafka \
         keycloak loki mailhog mailpit minio mosquitto n8n nats-server nexus node_exporter prometheus pulsar \
         rabbitmq sonarqube supervisor syncthing telegraf temporal vault zookeeper",
    ),
    (
        Languages,
        "ant asdf bun carthage clojure cocoapods coffeescript composer crystal dart dart-sdk deno dotnet \
         elixir erlang flutter fnm fvm gcc gforth ghc gleam go goenv gradle groovy guile hatch jenv julia \
         kotlin leiningen llvm lua luajit maven micromamba mingw-w64 miniconda mint mise mono n nasm nim node \
         nodenv nvm ocaml octave openjdk perl php phpbrew pipenv pipx pixi pnpm poetry pyenv pyenv-virtualenv \
         python python-tk r racket rbenv rebar3 ruby ruby-build rust rustup rye sbcl sbt scala sdkman-cli \
         swift tcl-tk typescript uv v virtualenv volta yarn yasm zig",
    ),
    (
        Ai,
        "agent-browser aichat aider ampcode beads block-goose-cli claude-code cliproxyapi codex crush engram \
         fabric-ai gemini-cli gentle-ai github-mcp-server goose hf llama.cpp llm mcp-grafana mlx mods \
         moshi-hook multica ollama omp openai-whisper openclaw-cli opencode opencode-v2 pi-coding-agent \
         qwen-code rtk summarize whisper-cpp whisper.cpp",
    ),
    (
        Development,
        "act actionlint allure apktool applesimutils arduino-cli asc ast-grep autoconf automake axe \
         bats-assert bats-core bats-file bats-support bazel bazelisk betterleaks binutils biome bison black \
         buf ccache cfn-lint clang-format cloc cmake codeql commitizen commitlint cscope ctags cue ddev \
         dfu-util doxygen entr eslint esptool exercism fastlane firebase-cli flex gdb gettext gh ghidra git \
         git-delta git-filter-repo git-flow git-flow-avh git-lfs gitleaks gitui glab glslang go-task \
         gobject-introspection golangci-lint goreleaser gotestsum graphviz grpc grpcurl hadolint hey hub hugo \
         hyperfine idb-companion ideviceinstaller ios-deploy jadx jekyll jj jmeter jupyterlab just k6 \
         kubeconform lazygit libimobiledevice libtool license-eye lld lldb make mercurial meson ninja \
         openapi-generator periphery pkg-config pkgconf plantuml platformio pre-commit prettier protobuf qt \
         radare2 renovate rizin ruff rust-analyzer scc sccache scrcpy semgrep shellcheck shfmt sonar-scanner \
         sourcery sphinx-doc stripe stripe-cli subversion supabase swiftformat swiftlint swig symfony-cli tig \
         tokei tree-sitter tree-sitter-cli trufflehog tuist typos-cli universal-ctags vale vegeta vite \
         watchexec wp-cli wrangler wrk xcbeautify xclogparser xcode-build-server xcodegen xcodes \
         xcresultparser xctesthtmlreport yamllint zizmor",
    ),
    (
        Operations,
        "ansible ansible-lint argo argocd aws-cdk aws-iam-authenticator aws-sam-cli aws-vault awscli \
         awscli-local awscurl azcopy azd azure-cli bicep borgbackup cf-cli chamber checkov cilium-cli colima \
         conftest container cosign crane crossplane ctop databricks dive docker docker-buildx \
         docker-completion docker-compose docker-credential-helper docker-machine doctl eksctl flux flyctl \
         granted grype hcloud helm helm-docs helmfile heroku hubble infisical istioctl jfrog-cli jsonnet k3d \
         k9s kind kopia krew kubecolor kubectl kubectx kubelogin kubernetes-cli kubeseal kustomize lazydocker \
         libvirt lima linkerd linode-cli minikube netlify-cli nomad oci-cli opa openshift-cli opentofu oras \
         osv-scanner packer podman podman-compose pulumi pup qemu railway rclone restic s3cmd s5cmd saml2aws \
         session-manager-plugin skaffold skopeo sops stern syft tart tenv terraform terraform-docs \
         terraform-ls terragrunt terrascan tfenv tflint tfsec tfswitch tilt trivy vagrant velero vendir \
         virt-manager",
    ),
    (
        Network,
        "age aircrack-ng amass aria2 autossh axel bandwhich bind bitwarden-cli ca-certificates certbot clamav \
         clash cloudflared croc curl curlie dnscrypt-proxy dog doggo feroxbuster ffuf freerdp frpc frps gnupg \
         gobuster gopass gpgme gping grpcui gsasl hashcat headscale httpie httpx hydra inetutils ipcalc iperf \
         iperf3 john john-jumbo lftp magic-wormhole masscan mihomo minisign mitmproxy mkcert mosh mtr ncftp \
         netcat ngrep ngrok nikto nmap nuclei openconnect openssh openssl openvpn pass pinentry pinentry-mac \
         privoxy proxychains-ng pwgen rsync rustscan samba shadowsocks-libev shadowsocks-rust sing-box socat \
         speedtest speedtest-cli speedtest-go sqlmap ssh-copy-id sshpass step stubby stunnel subfinder \
         tailscale tcpdump teleport telnet tor torsocks transmission-cli trippy unbound v2ray vault-cli \
         vsftpd websocat wget wget2 whois wireguard-go wireguard-tools wireshark xh xray ykman",
    ),
    (
        Media,
        "antiword asciidoc asciidoctor atomicparsley beets chafa chromaprint cmus djvulibre espeak-ng \
         exiftool ffmpeg ffmpeg-full flac fluid-synth gallery-dl ghostscript gifsicle gifski gnuplot \
         graphicsmagick gstreamer handbrake imagemagick imagemagick-full img2pdf jpeg jpeg-turbo jpeg-xl \
         jpegoptim lame libavif librsvg lux media-info mkvtoolnix moc mozjpeg mpd mplayer mpv mupdf \
         mupdf-tools ncmpcpp ocrmypdf optipng opus-tools oxipng pandoc pdftk-java pngquant poppler portaudio \
         potrace qpdf qrencode resvg sox spotify_player spotifyd streamlink svgo tectonic tesseract \
         tesseract-lang texlive timidity typst unpaper vips vorbis-tools weasyprint webp xpdf you-get \
         youtube-dl yt-dlp zbar",
    ),
    (
        Terminal,
        "ack aerospace antidote antigen asciinema atuin autojump bash bash-completion bat bbrew bc blueutil \
         borders bottom brightness broot brotli btop byobu bzip2 calcurse carapace cheat chezmoi cliclick \
         cmatrix colordiff coreutils cowsay cpio csvkit dasel dash difftastic diffutils direnv dockutil \
         dos2unix dua-cli duf dust duti dysk emacs exa expect ext4fuse eza fastfetch fd fdupes figlet \
         findutils fish fortune fx fzf gawk gdu glances glow gnu-getopt gnu-indent gnu-sed gnu-tar gnu-time \
         gnu-units gnu-which gogcli grep gron gum helix hello herdr htop ical-buddy jc jid jless joe jq \
         kakoune khal less lf links lolcat lsd lynx lz4 lzip m-cli mackup macmon mactop macvim mas mc mcfly \
         mdcat micro midnight-commander miller mmv mole moreutils most nano navi ncdu neofetch neovim \
         newsboat nnn ntfs-3g ntfs-3g-mac nushell oh-my-posh onefetch osx-cpu-temp p7zip par par2 parallel \
         pass-otp pigz powerlevel10k powershell procs pv python-yq qsv ranger reattach-to-user-namespace \
         rename ripgrep ripgrep-all rlwrap rmlint screen screenfetch sevenzip sheldon sketchybar skhd sl \
         smartmontools sshfs starship stow switchaudio-osx task taskwarrior-tui tcsh tealdeer \
         terminal-notifier the_silver_searcher thefuck timewarrior tldr tlrc tmux tmux-mem-cpu-load \
         tmuxinator todo-txt toilet toipe topgrade trash trash-cli tree ugrep unar unrar unzip upx vhs vim \
         w3m watch watchman wimlib xmlstarlet xsv xz yabai yadm yazi yq z zellij zinit zip zoxide zplug zsh \
         zsh-autosuggestions zsh-completions zsh-syntax-highlighting zstd",
    ),
    (
        Libraries,
        "abseil aom apache-arrow berkeley-db boost c-ares cairo capnp certifi cffi cjson cryptography \
         cyrus-sasl dav1d dbus docbook docbook-xsl eigen expat fb303 fbthrift fftw fizz flann fmt folly \
         fontconfig freetds freetype fribidi gdal gdbm gdk-pixbuf geos giflib glew glfw glib gmp gnutls gperf \
         gperftools graphite2 gtk+ gtk+3 gtk4 harfbuzz hdf5 help2man icu4c isl jansson jemalloc krb5 \
         leptonica little-cms2 m4 mbedtls mesa mpc mpfr ncurses netcdf nettle nlohmann-json nspr nss numpy \
         oniguruma onnxruntime openblas opencore-amr opencv openexr openjpeg openldap opus pango pcre pcre2 \
         pixman proj pycparser pytorch readline s2n scipy sdl12-compat sdl2 sdl2-compat sdl3 simdjson spdlog \
         speex srt svt-av1 tbb theora unixodbc utf8proc vulkan-headers vulkan-loader wangle wolfssl x264 x265 \
         xmlto yajl zlib zlib-ng",
    ),
];

/// Words in a description. The first group with one of them has it.
const WORDS: &[(Category, &[&str])] = &[
    (Libraries, &["library", "libraries", "bindings", "codec"]),
    (
        Ai,
        &[
            "ai",
            "llm",
            "llms",
            "language models",
            "coding agent",
            "openai",
            "chatgpt",
            "claude",
            "gemini",
        ],
    ),
    (
        Languages,
        &[
            "programming language",
            "scripting language",
            "compiler",
            "interpreter",
            "version manager",
            "package manager for python",
            "runtime environment",
            "version management",
        ],
    ),
    (
        Data,
        &[
            "database",
            "databases",
            "sql",
            "key value",
            "postgres",
            "postgresql",
            "mysql",
            "sqlite",
            "redis",
            "mongodb",
        ],
    ),
    (
        Operations,
        &[
            "kubernetes",
            "docker",
            "container",
            "containers",
            "aws",
            "amazon",
            "azure",
            "cloud",
            "terraform",
            "infrastructure",
            "kubectl",
            "virtual machine",
            "virtual machines",
            "helm",
            "deployment",
            "backup",
            "backups",
        ],
    ),
    (
        Media,
        &[
            "image",
            "images",
            "video",
            "audio",
            "music",
            "media",
            "pdf",
            "ocr",
            "fonts",
            "font",
            "photo",
            "subtitles",
            "mp3",
            "latex",
            "documents",
            "ebook",
        ],
    ),
    (
        Development,
        &[
            "git",
            "github",
            "gitlab",
            "build system",
            "build tool",
            "package manager",
            "dependency manager",
            "linter",
            "lint",
            "formatter",
            "debugger",
            "debugging",
            "source code",
            "static analysis",
            "testing",
            "developers",
            "xcode",
            "ios",
            "android",
            "swift",
            "javascript",
            "typescript",
            "python",
            "java",
            "rust",
            "golang",
            "language server",
            "code",
            "generator",
            "sdk",
            "test",
            "tests",
            "type checker",
            "framework",
            "parser",
        ],
    ),
    (
        Network,
        &[
            "network",
            "networking",
            "http",
            "https",
            "dns",
            "ssh",
            "vpn",
            "proxy",
            "tls",
            "ssl",
            "tunnel",
            "download",
            "downloader",
            "encryption",
            "password",
            "passwords",
            "security",
            "tcp",
            "udp",
            "ftp",
            "ip",
            "internet",
            "wireguard",
            "certificate",
            "certificates",
            "traffic",
            "client",
            "secrets",
            "vulnerability",
            "pentesting",
            "scanner",
        ],
    ),
    (
        Terminal,
        &[
            "terminal",
            "shell",
            "command line",
            "cli",
            "tui",
            "text editor",
            "file manager",
            "file",
            "files",
            "grep",
            "prompt",
            "json",
            "csv",
            "yaml",
            "text",
            "disk",
            "compression",
            "archive",
            "macos",
            "mac",
            "system",
        ],
    ),
];

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_name_is_there_once() {
        let mut names: Vec<&str> = NAMES.iter().flat_map(|(_, names)| names.split(' ')).collect();
        assert!(names.iter().all(|n| !n.is_empty() && !n.contains('@')));
        names.sort_unstable();
        let twice: Vec<_> = names.windows(2).filter(|w| w[0] == w[1]).collect();
        assert!(twice.is_empty(), "{twice:?}");
    }

    #[test]
    fn ids_are_unique() {
        let ids: std::collections::HashSet<_> = Category::ALL.iter().map(|c| c.id()).collect();
        assert_eq!(ids.len(), Category::ALL.len());
    }

    #[test]
    fn formulae_by_name_and_by_description() {
        for (name, about, service, category) in [
            ("postgresql", "Object-relational database system", true, Data),
            (
                "jq",
                "Lightweight and flexible command-line JSON processor",
                false,
                Terminal,
            ),
            (
                "colima",
                "Container runtimes on MacOS (and Linux) with minimal setup",
                true,
                Operations,
            ),
            // Not in the list.
            ("some-daemon", "Does something", true, Services),
            ("libfoo", "", false, Libraries),
            ("foo", "C library for reading images", false, Libraries),
            ("foo", "Kubernetes TUI, reimagined in Rust", false, Operations),
            ("foo", "AI coding agent for your terminal", false, Ai),
            ("foo", "Opinionated Lua code formatter", false, Development),
            ("foo", "Terminal file manager", false, Terminal),
            // "ai" is a word of its own here, not a part of one.
            ("foo", "Email maintainers", false, Other),
            ("foo", "", false, Other),
        ] {
            assert_eq!(Category::of_formula(name, about, service), category, "{name}: {about}");
        }
    }
}
