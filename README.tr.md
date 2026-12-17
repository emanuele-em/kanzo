<p align="center">
  <picture>
    <source media="(prefers-color-scheme: dark)" srcset="docs/img/kanzo-dark.jpg">
    <img alt="kanzo: sen ve kodlama ajanların için minik bir kanban panosu" src="docs/img/kanzo-light.jpg">
  </picture>
</p>

<p align="center">
  <a href="https://github.com/emanuele-em/kanzo/actions/workflows/ci.yml"><img src="https://github.com/emanuele-em/kanzo/actions/workflows/ci.yml/badge.svg" alt="CI"></a>
  <a href="https://crates.io/crates/kanzo"><img src="https://img.shields.io/crates/v/kanzo" alt="crates.io"></a>
  <a href="LICENSE"><img src="https://img.shields.io/badge/license-AGPL--3.0-blue" alt="AGPL-3.0"></a>
</p>

<p align="center">
  <a href="README.md">English</a> | <a href="README.zh.md">简体中文</a> | Türkçe | <a href="README.ja.md">日本語</a>
</p>

> [!NOTE]
> Bu, topluluk tarafından yapılmış bir çeviridir. En güncel bilgi için [İngilizce README](README.md)'ye bakın.

Kanzo, tarayıcında çalışan bir kanban panosuyla bir MCP sunucusunu tek bir 5,0 MB'lık programda birleştirir; böylece sen ve kodlama ajanların aynı görevler üzerinde çalışırsınız: tek bir bilgisayarda ya da hepsinin paylaştığı tek bir panoda. Hesap yok, sunucu yok, kurulum yok: `kanzo` komutunu çalıştır, çalışır.

Hiçbir dosyayı elle düzenlemezsin. Her şey şu üç yerden birinde yapılır:

- **pano**, tarayıcında, senin için;
- **MCP**, ajanların için: görev alırlar, kartları taşırlar ve yorum yazarlar;
- **`kanzo` komutu**, terminal ve betikler için.

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="docs/img/board-dark.gif">
  <img alt="Kanzo panosu: sen izlerken ajanlar kartları taşıyor, ⌘K herhangi bir projedeki görevi buluyor, bir görev başka birini bekleyecek şekilde ayarlanıyor, seçilen iki görev birlikte sürükleniyor, liste görevleri duruma göre grupluyor, kenar çubuğu daralıyor, Dizüstü A panoyu paylaşıyor ve Dizüstü B katılıyor; paylaşılan projeler kenar çubuğunda kendi projelerinin altında görünüyor" src="docs/img/board-light.gif">
</picture>

## Kurulum

> [!TIP]
> **Ajanına söylemen yeterli:** *"github.com/emanuele-em/kanzo adresinden Kanzo'yu kur."*

```sh
curl -LsSf https://github.com/emanuele-em/kanzo/releases/latest/download/kanzo-installer.sh | sh
```

macOS ve Linux için; bütün Raspberry Pi modelleri dahil. Windows'ta PowerShell'de:

```powershell
powershell -ExecutionPolicy Bypass -c "irm https://github.com/emanuele-em/kanzo/releases/latest/download/kanzo-installer.ps1 | iex"
```

İkisi de Kanzo'yu `PATH`'ine ekler; bundan sonra açacağın terminallerde geçerli olur. Kurulumu yaptığın terminalde kullanmak için `source $HOME/.cargo/env` çalıştır (fish'te `env.fish`) ya da yeni bir terminal aç.

Ya da [son sürümden](https://github.com/emanuele-em/kanzo/releases/latest) Windows zip dosyasını indir ve `kanzo.exe`'yi `PATH`'inde bulunan `bin` adlı bir klasöre koy, örneğin `%USERPROFILE%\.cargo\bin`: pano kendini yalnızca orada güncelleyebilir.

macOS ve Linux'ta Homebrew ile de kurabilirsin; `brew upgrade kanzo` onu günceller:

```sh
brew install kanzo
```

Her sürüm GitHub tarafından imzalanır: indirdiğin dosyayı `gh attestation verify <dosya> --repo emanuele-em/kanzo` ile doğrula. Ya da Cargo ile:

```sh
cargo install kanzo
```

## Başlat

> [!TIP]
> **Ajanına söylemen yeterli:** *"Kanzo'yu başlat ve oturum açınca çalışır halde kalsın."*

```sh
kanzo
```

Pano http://localhost:4242 adresinde açılır. Bütün kurulum bundan ibaret: ilk çalıştırma `~/kanzo` klasörünü oluşturur ve panonun tamamı orada durur.

| Tuş | Ne yapar |
| --- | --- |
| `n` | Yeni görev |
| `/` ya da `⌘K` | Bütün projelerde ara |
| `f` | Panoyu filtrele; `↵` filtreyi korur |
| `Tab` | Açıklamaya geç |
| `⌘↵` | Kaydet ve kapat |
| `Esc` | Açıklamaya ya da etiketlere yazdığını korur; diğer alanlarda iptal eder |

## Panoyu kullan

> [!TIP]
> **Ajanına söylemen yeterli:** *"kanzo#12'yi human olarak işaretle ve URL'sini github.com/acme/api/pull/482 yap."*

- **Terminalden:** `kanzo add "Fix the login redirect"`, bir ajanın yapacağı gibi, klasörün git reposuna bağlı projeye görev ekler; bu bilgisayar paylaşılan bir panoya katıldıysa oraya ekler. `-p api` projeyi seçer.
- **Görev seçme:** `⌘` ile tıkla ya da panonun boş bir yerinde sürükle; sonra hepsini birlikte taşı, etiketle ya da sil. Birini sürüklersen diğerleri de peşinden gelir.
- **Liste görünümü:** liste simgesi aynı görevleri sıralanıp gruplanabilen satırlar olarak gösterir.
- **İnsan görevleri:** bir görevi Human olarak işaretlersen ajanlar onu sana bırakır. Kişi simgesi yalnızca bunları gösterir.
- **Öncelik:** bir göreve P0 (en yüksek) ile P3 arasında bir öncelik ver. Ajanlar önce yüksek öncelikli görevleri alır; önceliği olmayan bir görev P2 sayılır, yani öncelik kullanmayan bir pano eskisi gibi çalışır. Liste önceliğe göre sıralanıp gruplanabilir. Ajanlar bunu `priority` ile ayarlar. Settings'te Priority'yi kapatırsan ajanlar yine sütundaki sıraya göre gider.
- **Görseller:** bir göreve ya da yoruma yapıştır veya sürükleyip bırak. Ajanlar dosyaları yolla ekler: `create_task`, `update_task` ve `add_comment` için `images` argümanına PNG, JPEG, GIF veya WebP dosyalarının virgülle ayrılmış yollarını ver; her biri en fazla `image_limit` MiB (varsayılan 25 MiB) olabilir; `file://` bağlantısı da çalışır. Katılınan bir panoda dosya ajanın bilgisayarında okunur ve yüklenir.
- **Başka projeye taşıma:** görev panelinden projeyi seç. Numarası aynı kalır, yani `api#12` `web#12` olur. Ajanlar bunu `project` ile taşır.
- **Bağlantılar:** göreve bir URL ver (örneğin pull request'i) ve kartından aç. Ajanlar bunu `url` ile ayarlar.
- **Dosyalar:** bir açıklamada ya da yorumda `[ad](file:///yol)` editöründe açılır.
- **Görev paneli:** boyutunu değiştirmek için sol kenarını sürükle ya da bütün pencereye genişlet. Varsayılana döndürmek için kenara çift tıkla.
- **Kenar çubuğu:** aramanın yanındaki panel düğmesi onu simgelerine kadar daraltır. Listeyi yeniden sıralamak için bir projeyi sürükle; paylaşılan panoda bu herkes için geçerli olur. Açık görevi olmayan bir projeyi **⋯** menüsünden arşivleyebilirsin (**Archive**): diğerlerinin altındaki katlanmış **Archived** grubuna geçer ve görevlerini korur; yeniden açık bir görevi olana kadar ajanların `list_projects` listesinde görünmez. **Restore** onu geri getirir.
- **Uygulama:** Chrome ya da Edge'de kenar çubuğunun altındaki **Install app** panoyu ayrı bir uygulama yapar. `⌘1`–`⌘8` bir proje seçer, `⌘9` sonuncusunu, `⌘0` hepsini. macOS'ta bundan sonra `kanzo`, varsayılan portta, sekme yerine bu uygulamayı açar.
- **Güncellemeler:** yeni sürüm çıktığında kenar çubuğu bunu önerir. Tek tıkla kurulur.

## Ajanlarını bağla

> [!TIP]
> **Ajanına söylemen yeterli:** *"Kanzo'yu MCP sunucun olarak ekle,"* sonra ajanı yeniden başlat.

```sh
kanzo connect
```

Kanzo'yu Claude Code, Codex ve Gemini CLI'dan kurulu olanlara, her birinin kendi komutuyla ekler. İstediğin zaman yeniden çalıştır: Kanzo'su olan ajana dokunmaz. Ya da elle ekle:

```sh
claude mcp add kanzo --scope user -- kanzo mcp   # Claude Code
codex mcp add kanzo -- kanzo mcp                 # Codex
gemini mcp add --scope user kanzo kanzo mcp      # Gemini CLI
```

Diğer MCP istemcileri: `kanzo mcp` çalıştır (Raycast gibi uygulamalar `which kanzo` ile bulacağın tam yolu ister) ya da çalışan panonun `http://localhost:4242/mcp` adresini kullan.

Sonra şunu iste: *"kanzo'dan sıradaki görevi al ve yap."* Ajan:

- projeyi, bulunduğu reponun git remote adresinden bulur; projenin ⋯ menüsünden başka repolar da bağlayabilirsin;
- kartı `doing` sütununa taşır ve çalışırken yorum yazar;
- `review` aşamasında, oturumuna nasıl devam edileceğini yorum olarak yazar.

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="docs/img/task-dark.jpg">
  <img alt="Panoda açık bir görev: Claude Code'un yorumları, bunlardan biri oturumuna nasıl devam edileceğini söylüyor, altında bir yanıt" src="docs/img/task-light.jpg">
</picture>

## Bir görevi devret

> [!TIP]
> **Ajanına söylemen yeterli:** *"durduğunda kanzo#12'yi bir devir yorumuyla bana review'a taşı."*

Tek bir `update_task` çağrısı görevi taşır ve `comment`'ini kaydeder; yorum ajanın istemci adıyla imzalanır. İkisi birlikte kaydedilir ya da hiçbiri: boş bir yorum, 16 KiB'tan uzun bir yorum ya da reddedilen herhangi bir değişiklik hiçbir şey kaydetmez.

- **Sana:** `status: "review"` ile `escalated: true`. Görev bir sonraki taşınışına kadar kartta **Escalated** yazar; `todo`'ya geri sürüklersen görev yine ajanlara kalır. Settings'te Notifications açıksa pano sana haber verir.
- **Başka bir ajana:** yorumla birlikte `status: "todo"`; sonraki ajan onu `get_task` ile okur.
- **Kimde:** `doing` içindeki bir kart, onu `next_task` ya da `update_task` ile alan ajanı ve görevin en son ne kadar önce değiştiğini gösterir. Ajanlar bunu `list_tasks` ve `get_task` içinde görür. `doing`'den çıkınca silinir. Kanzo duran bir ajanı hâlâ çalışandan ayıramaz: yalnızca eskiyen bir kart bunun işaretidir, onu `todo`'ya geri sürüklemek sonraki ajana verir.
- **Ne yazılır:** ne olduğu; sırlar ya da konuşmanın tamamı değil:

  ```text
  Completed: biten iş
  Remaining: kalan iş
  Verified: neyin nasıl kontrol edildiği
  Next step: ilk yapılacak şey
  ```

## Fikirleri backlog'a park et

Settings'te Backlog'u açarsan ajanların dokunmadığı bir sütun gelir; görevlerini `todo` sütununa taşıyana kadar orada bekler. Bir sütunun başındaki `+` o sütunda görev açar; böylece bir fikir doğrudan backlog'a gider.

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="docs/img/backlog-dark.jpg">
  <img alt="Backlog sütunu açık pano, Todo sütununun solunda" src="docs/img/backlog-light.jpg">
</picture>

## Bir görevi silmeden kapat

> [!TIP]
> **Ajanına söylemen yeterli:** *"kanzo#12'yi kapat, yapmayacağız."*

Settings'te Closed'u açarsan `done` sütunundan sonra, yapılmayacak görevler için bir sütun gelir. Bir görevi silersen yorumları ve görselleri kaybolur; kapatırsan kalır, başka bir sütuna taşıyınca da yeniden açılır.

- **Done gibi bitmiş sayılır:** kapalı bir görev onu bekleyen görevleri engellemez, `next_task` onu hiç almaz ve projesi onu açık saymaz.
- **Ajanlar için:** `update_task` ile durum `closed` yapılır. `list_tasks`, biten görevler gibi kapalı görevleri de `closed` veya `all` istenmedikçe listelemez.
- **Yalnızca en yeniler:** pano, done sütununda olduğu gibi en yeni 50 kapalı görevi yükler; daha eskiler için bir düğme vardır.

## Bir görevi başkalarını beklet

> [!TIP]
> **Ajanına söylemen yeterli:** *"kanzo#12, #10 ve #11'i beklesin."*

- **Ayarlama:** görevin panelindeki Waits on alanına yaz; projedeki görevleri bulup seç. Ajanlar `waits_on` gönderir.
- **O görevler bitene kadar:** `next_task` onu atlar; kartı soluk görünür ve neyi beklediğini yazar. Sen yine de elle taşıyabilirsin.
- **Ne sayılır:** yalnızca `done`, bir de o sütunu açtıysan `closed`. `review` aşamasındaki bir görev hâlâ engeller.
- **Bulma:** `is:waiting` ile filtrele.

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="docs/img/waits-dark.jpg">
  <img alt="Bir görevin paneli: Waits on alanına log yazılmış, seçmek için iki görev öneriliyor; yanında Waits on #7 yazan soluk bir kart" src="docs/img/waits-light.jpg">
</picture>

## Değişikliklere tepki ver

> [!TIP]
> **Ajanına söylemen yeterli:** *"todo'ya bir kanzo görevi düştüğünde bir ajan başlatan bir betik yaz."*

Bir servis, panonun tamamını tekrar tekrar okumadan değişiklikleri takip edebilir; örneğin bir görev `todo`'ya geldiğinde bir ajan başlatabilir.

- **Başla:** `GET /api/events` şunu döndürür: `{"events": [], "last": "41.9f3c…"}`. Bir imleç olan `last`'ı sakla; `0` ilk olaydan öncesi demektir.
- **Takip et:** `GET /api/events?since=<last>&wait=25` bir şey değişir değişmez yanıt verir, olay olmazsa 25 saniye sonra. Bir dahaki sefere yeni `last`'ı gönder. Tek bir proje için `project=api` ekle.
- **Ne alırsın:** her olayda `id`, `at`, `kind` (`task.created`, `task.moved`, `task.updated`, `task.deleted`, `comment.added`), `api#12` gibi `task`, `project` ve gerektiğinde `from` ile `to` (sütunlar) ve bir yorumun `author`'ı bulunur. Bir düzenleme bir olaydır: sütunu değiştiriyorsa, başka neyi değiştirirse değiştirsin `task.moved`, değiştirmiyorsa `task.updated`. Bir sütundaki kartları yeniden sıralamak olay sayılmaz. Başka bir projeye taşınan görev yeni projenin altında bildirilir.
- **Hiçbir şey kaybolmaz:** olay, değişiklikle aynı işlemde (transaction) yazılır. Son 1.000 olay saklanır, ya da Settings'te Board altında yazan sayı kadar.
- **Yanıt `"reset": true` diyorsa baştan başla:** imleç bu panonun hiçbir olayını göstermiyor, çünkü olay silindi ya da pano değiştirildi (örneğin `kanzo sync` ile). Panoyu yeniden oku, sonra `last`'tan devam et.
- **Başka bir panoya katılmış bir bilgisayarda** `/api/events` bu bilgisayarın kendi panosudur; paylaşılan panonun olayları `/remote/api/events` adresindedir.

## Filtrele ve ara

> [!TIP]
> **Ajanına söylemen yeterli:** *"billing etiketli sıradaki kanzo görevini al,"* ya da *"kanzo'da tag:billing ile kalanları listele."*

Panonun filtresi (`f`), arama (`/`) ve `list_tasks` ile `next_task`'ın `filter` parametresi aynı sözcükleri anlar, GitHub'daki gibi:

- Her parça eşleşmelidir.
- `-` bir niteleyiciyi tersine çevirir: `tag:billing -status:done`.
- Niteleyiciler yazarken maviye döner.

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="docs/img/filter-dark.jpg">
  <img alt="Kayıtlı tag:backend çipi ve filtre kutusunda is:waiting ile filtrelenmiş pano; eşleşen iki görev, her biri neyi beklediğini söylüyor" src="docs/img/filter-light.jpg">
</picture>

| Niteleyici | Bulduğu | Örnek |
| --- | --- | --- |
| `tag:` | tam olarak o etiket | `tag:bug`, `tag:"needs review"` |
| `status:` | bir sütun | `status:doing` |
| `project:` | bir proje | `project:api` |
| `title:`, `description:`, `url:`, `comment:` | o alandaki metin | `title:login`, `comment:"on hold"` |
| `id:`, `comments:`, `images:` | bir sayı ya da aralık | `id:12`, `comments:>2`, `images:1..3` |
| `created:`, `updated:` | bir tarih ya da aralık | `created:2026-11-05`, `updated:<2026-01-31` |
| `priority:` | bir öncelik ya da aralık | `priority:P0`, `priority:<=P1` |
| `is:human` | ajanlara değil, sana ait görevler | `-is:human` |
| `is:waiting` | bitmemiş görevleri bekleyen görevler | `-is:waiting` |
| `is:escalated` | bir ajanın sana devrettiği görevler | `is:escalated` |
| `has:`, `no:` | `description`, `priority`, `tags`, `url`, `comments` ya da `images` | `has:url`, `no:tags` |

Geri kalan her şey düz metindir. Bir ifade için tırnak kullan, `"on hold"`; niteleyiciye benzeyen bir metni aramak için de, `"tag:bug"`. Ajanlar, Settings'te gizlediğin bir özellik üzerinden filtreleme yapamaz.

## Birden çok bilgisayarda kullan

İki yol var, ikisi de kurulum gerektirmez: tek panoyu canlı paylaş ya da makineler arasında eşitle.

### Canlı paylaş

> [!TIP]
> **Ajanına söylemen yeterli:** bir bilgisayarda *"Kanzo panomu paylaş,"* diğerlerinde *"192.168.1.20 adresindeki Kanzo panosuna katıl."*

Birden çok bilgisayar, tek pano, aynı anda: herkes aynı görevleri görür ve her ajan onlar üzerinde çalışır.

1. Panonun bulunduğu bilgisayarda New task'ın yanındaki paylaşma simgesine tıkla ve **Share this board**'u aç. Gösterdiği adreslerden birini kopyala.

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="docs/img/share-dark.jpg">
  <img alt="Panonun bulunduğu bilgisayardaki paylaşma penceresi: paylaşım açık, kopyalanacak adresler ve bağlı bilgisayarlar" src="docs/img/share-light.jpg">
</picture>

2. Diğer her bilgisayarda paylaşma simgesine tıkla, adresi yapıştır ve **Join**'e tıkla.

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="docs/img/join-dark.jpg">
  <img alt="Paylaşılan panoya bağlı başka bir bilgisayar: kenar çubuğu önce bu bilgisayarın projelerini, sonra paylaşılan panonunkileri listeliyor; paylaşma penceresinde Leave düğmesi var" src="docs/img/join-light.jpg">
</picture>

Hiçbir şey yeniden başlamaz ve hiçbir şeyi ayarlamak gerekmez. Kenar çubukları, paylaşılan panonun projelerini kendi projelerinin altında gösterir, böylece özel projeleri bir tık uzakta kalır; ajanları da paylaşılan panoyu aynı `kanzo mcp` üzerinden kullanır ve projeyi hâlâ çalıştıkları repodan bulur. Paylaşımı istediğin an kapat ya da **Leave**'e tıkla.

Terminalden ya da bir ajan için bu `kanzo share on` ve `kanzo join <adres>`, sonra da `kanzo share off` ve `kanzo leave` komutlarıdır.

Pano nerede durursa dursun aynı iki komut çalışır; yalnızca adres değişir:

**Senin bilgisayarın panosunu paylaşır.** Diğerleri aynı ağda, kendi bilgisayarlarından katılır.

```mermaid
flowchart LR
  B["💻 Laptop B<br><code>kanzo#nbsp;join#nbsp;192.168.1.20</code>"] -- home network --> A["💻 Laptop A<br><i>192.168.1.20</i><br><code>kanzo#nbsp;share#nbsp;on</code>"]
```

**Panoyu bir Raspberry Pi tutar.** Her bilgisayar ona katılır ve hiçbirinin açık kalması gerekmez.

```mermaid
flowchart LR
  A["💻 Laptop A<br><code>kanzo#nbsp;join#nbsp;192.168.1.50</code>"] -- home network --> pi["🍓 Raspberry Pi<br><i>192.168.1.50</i><br><code>kanzo#nbsp;share#nbsp;on</code>"]
  B["💻 Laptop B<br><code>kanzo#nbsp;join#nbsp;192.168.1.50</code>"] -- home network --> pi
```

**Raspberry Pi başka bir yerde, internet üzerinden.** Pi'ye ve her bilgisayara [Tailscale](https://tailscale.com), [NetBird](https://netbird.io) ya da WireGuard gibi bir VPN kur: `kanzo share on` o zaman Pi'nin VPN adresini de gösterir.

```mermaid
flowchart LR
  A["💻 Laptop A<br><code>kanzo#nbsp;join#nbsp;100.101.32.7</code>"] -- VPN --> net(("🌐 Internet"))
  B["💻 Laptop B<br><code>kanzo#nbsp;join#nbsp;100.101.32.7</code>"] -- VPN --> net
  net -- VPN --> pi["🍓 Raspberry Pi<br><i>100.101.32.7</i><br><code>kanzo#nbsp;share#nbsp;on</code>"]
```

Bir Pi'de `kanzo service install`, yeniden başlatmadan sonra panonun çalışmaya devam etmesini sağlar. Oturum açma yoktur: yalnızca güvendiğin bir ağda paylaş.

### Makineler arasında eşitle

> [!TIP]
> **Ajanına söylemen yeterli:** *"Kanzo panomu eşitle,"* ya da ilk seferde *"Kanzo eşitlemesini github.com/sen/kanzo-data ile kur."*

Sırayla kullandığın makineler arasında panoyu taşımak için, sahibi olduğun özel bir git reposu panoyu eşit tutar.

1. GitHub'da ya da git'in push yapabildiği herhangi bir yerde [boş bir özel repo oluştur](https://github.com/new?name=kanzo-data&visibility=private).
2. Kenar çubuğunun altındaki Settings'e tıkla, Sync'i seç ve reponun URL'sini yapıştır. Kanzo `~/kanzo`'yu bir git reposu yapar ve panoyu push eder.
3. Diğer her makinede aynı URL ile aynısını yap: Kanzo orada zaten bulunan panoyu kullanmayı önerir.

Bundan sonra makine değiştirdiğinde Sync'i seç ya da `kanzo sync` çalıştır. Panoyu commit eder, pull ya da push yapar; pano ve ajanların çalışırken de güvenlidir. İki makine de panoyu değiştirdiyse Kanzo hangisinin kalacağını sorar. Başka bir repoya geçmek için Settings'te, Sync altında değiştir.

**Tarayıcısı olmayan bir sunucuda** eşitlemeyi terminalden kur. Kanzo sunucunun kendi `git`'ini çalıştırır, bu yüzden önce git'e oturum açmanın bir yolunu ver:

1. Boş özel repoyu herhangi bir bilgisayardan oluştur.
2. Sunucuda birini seç:
   - **SSH üzerinden bir deploy key.** `ssh-keygen -t ed25519` çalıştır ve her soruda Enter'a bas: pano parola yazamaz. GitHub'da reponun Settings'ini, sonra Deploy keys'i aç, `~/.ssh/id_ed25519.pub` dosyasının içeriğini ekle ve **Allow write access**'i işaretle. Anahtar yalnızca o repoyu açar. Reponun URL'si `git@github.com:sen/kanzo-data.git` olur.
   - **HTTPS üzerinden bir token.** GitHub ayarlarında, Developer settings altında, yalnızca o repo için, **Contents** izni okuma ve yazma olan bir fine-grained personal access token oluştur. `git config --global credential.helper store` çalıştır; böylece git bir sonraki adımda yazdıklarını saklar. URL `https://github.com/sen/kanzo-data` olur.
3. `kanzo sync --repo <url>` çalıştır. Git bir kez sorar: anahtarla github.com'a güvenilip güvenilmeyeceğini, token'la kullanıcı adını ve parolanı. Parola olarak token'ı yapıştır. Kanzo sonra panoyu push eder ya da repoda zaten bulunan panoyu nasıl kullanacağını söyler.
4. Bundan sonra `kanzo sync` çalıştır ya da panoda Sync'i seç. İkisi de bir daha sormaz.

Git token'ı `~/.git-credentials` dosyasında, yalnızca senin kullanıcının okuyabildiği düz metin olarak saklar. Token'ı asla URL'ye koyma: Kanzo URL'yi Settings'te gösterir.

## Komutlar

| Komut | Ne yapar |
| --- | --- |
| `kanzo` | Panoyu http://localhost:4242 adresinde başlatır ve açar; başka port için `--port`, açmamak için `--no-open` |
| `kanzo service install` | Panoyu çalışır tutar ve oturum açılınca başlatır; `uninstall` kaldırır |
| `kanzo mcp` | Ajanlar için MCP sunucusu: onu sen değil, ajanlar başlatır |
| `kanzo connect` | Kanzo'yu bu bilgisayarda kurulu kodlama ajanlarına ekler: Claude Code, Codex ve Gemini CLI |
| `kanzo add "<başlık>"` | Bu klasörün git reposuna bağlı projeye görev ekler; başka proje için `-p <proje>`, ayrıca `-d <açıklama>`, `--tags bug,ui`, `--priority P1`, `--status doing`, `--waits-on api#12`, `--human` |
| `kanzo share on` | Panoyu ağındaki diğer bilgisayarlarla paylaşır; `off` paylaşımı durdurur, pano çalışmaya devam eder |
| `kanzo join <ip>` | Başka bir bilgisayarın paylaştığı panoyu bu bilgisayarın panosundan ve ajanlarından kullanır; `kanzo leave` geri döner |
| `kanzo sync` | Panoyu commit eder, pull ya da push yapar; `--repo <url>` repoyu ayarlar, iki taraf da değiştiyse `--keep-local` ya da `--keep-remote` |
| `kanzo export` | Panoyu Markdown olarak yazdırır; JSON için `-f json`, tek proje için `-p <proje>`, dosyaya kaydetmek için `-o <dosya>` |
| `kanzo update` | Son sürümü kurar ve panonun hizmetini yeniden başlatır; pano da yeni sürümleri önerir |
| `kanzo init` | Veri klasörünü oluşturur; ilk çalıştırma da bunu yapar |
| `kanzo --version` | Sürümü yazdırır |

Her komut, başka bir veri klasörü kullanmak için `--home <klasör>` alır.

## Ayarlar

> [!TIP]
> **Ajanına söylemen yeterli:** *"Kanzo'yu 4300 portunda çalıştır."*

Her şey `~/kanzo` içinde durur: pano `kanzo.db`'de, ayarlar `config.toml`'da. İkisini de açman gerekmez; başka bir klasör için `--home` ya da `KANZO_HOME` kullan.

```toml
port = 4242
listen = "127.0.0.1"   # sharing opens the board to your network; "0.0.0.0" keeps it open
mcp_http = true        # MCP at /mcp
image_storage = "images"   # any folder in the data folder, or "blob" to keep new images' bytes in kanzo.db (applies after a restart)
image_limit = 25           # in MiB, largest image an upload may have
editor = "/usr/local/bin/cursor"   # opens file:/// links; on macOS, your text editor without it
hosts = ["board.example.ts.net"]   # names a reverse proxy here serves the board under, at the root or a path like /kanzo/; they can't open files or change sharing
```

İkisi görsellerle ilgili: `image_storage`, yeni görüntü dosyalarının tutulacağı veri klasöründeki klasörü adlandırır (varsayılan `"images"`); `"blob"` ise yeni eklerin baytlarını bunun yerine `kanzo.db`'de tutar (ek başına bir kopya). `image_limit`, bir yüklemenin sahip olabileceği en büyük görüntüdür, MiB cinsinden (varsayılan 25 MiB). İkisi de bir sonraki başlatmadan itibaren yeni eklenen görüntüler için geçerlidir; zaten kaydedilmiş olanlar oldukları yerde kalır ve sunulmaya devam eder.

Bu ayarlar her makinede ayrı kalır: `kanzo sync` onları dışarıda bırakır.

Panodaki ayarlar:

- **Görev özellikleri:** etiketler ya da yorumlar gibi birini kapatırsan panoda gizlenir ve ajanlara gönderilenlerin dışında kalır. Hiçbir şey silinmez.
- **Dil:** Board altında, İngilizce ya da Çince.
- **Tema:** Board altında, sistem, açık ya da koyu.
- **Bildirimler:** Board altında aç; bir ajan bir görevi sana devrettiğinde bu bilgisayar, Kanzo çalıştığı sürece hiçbir pano sayfası açık olmasa bile sana haber verir. Bildirime tıklarsan görev yüklü uygulamada ya da bir pano sekmesinde açılır. Paylaşılan bir panoya katılmış bir bilgisayarda, o panonun devrettikleri bildirilir. Pano ilk açıldığında ve her güncellemeden sonra, sen açana ya da kapatana kadar bunu açmayı önerir. Web Push destekleyen, çalışan ve internete bağlı bir tarayıcı (Chrome, Edge, Firefox, Safari 16 ve sonrası) ve localhost'ta ya da https ile açılmış bir pano gerekir. Kanzo tarayıcının push servisine boş bir bildirim gönderir, tarayıcı da neyi göstereceğini Kanzo'ya sorar; yani hiçbir görev o servisten geçmez.
- **What's new:** About altında, bu sürümün notları.

## Küçük ve hızlı

| | |
| --- | --- |
| Program | 5,0 MB, SQLite dahil |
| Bellek | boştayken 5 MB, 3.000 görevle 12 MB |
| Başlama | 3 ms |
| 3.000 görevlik pano | tarayıcıda 17 ms'de yüklenir |
| Ajanların araç listesi | yaklaşık 1.000 token, oturum başına bir kez |
| Ajanların yanıtları | 10 ile 60 token arası düz metin |

Apple M4 üzerinde ölçüldü.

## Topluluk entegrasyonları

[Kanzo for VS Code](https://github.com/philipdenys/kanzo-vscode) ile panoyu bir editör sekmesinde görüntüleyebilir ve TODO yorumlarını görevlere dönüştürebilirsiniz. Eklentinin bakımını Philip Denys bağımsız olarak yürütür.

## Lisans

[AGPL-3.0](LICENSE): kullan, değiştir ve paylaş; değiştirilmiş bir sürümü ağ üzerinden sunarsan kaynak kodunu da paylaş. Katkı için [CONTRIBUTING](.github/CONTRIBUTING.md)'e bak.

<sub>mcp-name: io.github.emanuele-em/kanzo</sub>
