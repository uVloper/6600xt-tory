# Reestruturação arquitetural do VIctory — auditoria e proposta

Estado: **proposta para revisão**. Nenhum código de produção foi alterado
nesta etapa.

Base: branch `perf/list-reuse-fix` (`a5b5b2c`), logs em `diagnostics/`
(memory-audit, snapshot-on-demand, gpuro, windows-bar, allocator-trim,
list-probe; todos de 01/12/2026, RX 6600 XT 8 GB, Ryzen 5 5500, 16 GB).

Convenções: **[medido]** = número tirado dos logs; **[código]** = lido no
código-fonte; **[hipótese]** = precisa de medição antes de virar decisão.

---

## 1. Resumo

O VIctory emula a memória unificada do console **copiando** a memória do
título para buffers do host, e mantém essas cópias coerentes com
write-watch, guardas de proteção, snapshots, comparações e copy-back.
Esse mecanismo é hoje o principal consumidor de memória e de CPU:

- **[medido]** 4,1–4,5 GB de cópias host vivas (3,3–3,6 GB em janelas),
  na RAM que a GPU pode usar (orçamento ~7,3 GB, uso ~6,6 GB).
- **[medido]** 230–240 MB/frame de snapshots; copy-back (thread relay) de
  250–580 ms/frame no mundo, dos quais **65–87% numa única etapa,
  "ranges done with"** (`Shadow::copy_back_done`).
- **[medido]** GPU ocupada só 10–44%; o título espera 180–440 ms/frame no
  present pelas submissões em voo. O gargalo é CPU e paginação.

A proposta central é **zero-copy estrutural**: a memória do título passa a
ser a memória que a GPU lê, por heaps D3D12 abertos sobre ela, com um
**page pool segmentado** compatível com isso. Onde zero-copy é possível,
somem cópia, refresh, snapshot, comparação, copy-back e as referências
persistentes dos descritores às janelas. O restante (texturas com layout
do console, buffers quentes na VRAM) continua com cópia, mas num modelo de
tempo de vida limpo.

Antes de implementar, três medições decidem a viabilidade (seção 8, fase 0).

---

## 2. Mapa da arquitetura atual

### 2.1 Como a memória do título existe no host

| Origem (console) | Implementação (host) | Tamanho [medido] |
|---|---|---|
| `XMemVirtualAlloc` (heaps do título) | `VirtualAlloc2` privado, com `MEM_WRITE_WATCH`, em endereços de console (< 2^40) | 3,1 GB comprometidos |
| `XMemAllocatePhysicalPages` (page pool) | 4 seções (230, 311, 194, 4.170 MB) sobre arquivo esparso temporário (`VICTORY_PAGE_POOL_FILE=1`); sem o switch, `SEC_RESERVE` no pagefile | 4,7 GB de seção |
| `XMemMapPhysicalPages` (vistas) | `MapViewOfFile3` sobre placeholders, página de 64 KiB por vez, várias vistas da mesma página | 5,6–6,9 GB de vistas (0,5–1,1 GB na RAM) |
| Descriptor heaps | memória do processo; o título escreve bytes de descritor RDNA2 (32 B) | — |

Arquivos: `victory-hle/src/modules/xmem.rs` (`XMemVirtualAlloc`,
`XMemAllocatePhysicalPages`, `sparse_physical_section`, `map`, `show`,
`map_alias`).

### 2.2 Como a GPU do host vê essa memória

```
memória do título (privada / vistas de seções)
   │  write-watch (privada) │ guardas read-only + vectored handler (vistas)   [watch.rs]
   ▼
cópias host (Shadow)                                                         [shadow.rs]
   ├─ cópia de buffer do título  (BUFFERS: buffer inteiro, na 1ª view)
   ├─ janela (LOOSE: célula de 4 MiB fora de buffers; root views sem tamanho)
   ├─ cópia exata (EXACT: view desalinhada)
   └─ cópia na VRAM (card_for: buffer ≥ 16 MiB; staging na RAM + VRAM + "before" na VRAM)
   │  refresh antes da submissão (páginas escritas desde a última vez)
   ▼
descritores host (HostHeap)                                                  [descriptor/host.rs]
   ├─ sync_heaps: bytes de descritor do título → descritores host          [descriptor.rs]
   ├─ passada de views do heap (shaders que indexam o heap)                  [draw.rs heap_buffer_pass]
   └─ kept[slot] = referência forte ao recurso (impede liberar)
   ▼
listas host (HostList) → submissão (Host::submit) → fila → relay            [host.rs, list.rs, queue/behind.rs]
   │  escritas declaradas por shaders (UAV): snapshot antes                  [Shadow::writing]
   ▼
após a GPU: comparação cópia × snapshot, merge dword a dword na memória do
título, "ranges done with" (libera snapshot)                                 [Shadow::copy_back_with, land.rs]
```

Texturas seguem um caminho paralelo: memória do título (layout tiled do
console) → detile na staging (upload, RAM) → cópia para textura host (VRAM)
[`texture.rs`, `resource.rs`, `pool.rs`].

### 2.3 Dependências entre subsistemas

```mermaid
graph TD
  XMEM[victory-hle xmem<br/>alocação, seções, vistas] -->|title_memory_allocated / remapped / view / freed| WATCH[watch.rs<br/>write-watch, guardas, journal]
  XMEM -->|title_memory_section / view| INPLACE[inplace.rs<br/>heaps abertos, census]
  WATCH --> SHADOW[shadow.rs<br/>BUFFERS, LOOSE, EXACT, card copies,<br/>snapshots, copy-back]
  INPLACE --> SHADOW
  SHADOW --> DESC[descriptor/host.rs<br/>HostHeap, kept, mirror]
  DESC --> DRAW[draw.rs<br/>tabelas, heap_buffer_pass]
  SHADOW --> DRAW
  DRAW --> LIST[list.rs / HostList<br/>scratch, preludes, allocators]
  LIST --> HOST[host.rs<br/>submit, flights, relay, sweep]
  HOST --> LAND[land.rs<br/>merge de escritas da GPU]
  LAND --> SHADOW
  HOST --> RES[residency.rs / pool.rs<br/>admissão, pools]
  RES --> SHADOW
  RES --> TEX[texture.rs / resource.rs<br/>staging, texturas host]
  WATCH --> TEX
  TEX --> DESC
  QUEUE[queue.rs / behind.rs<br/>ASYNC_SUBMIT, Lane] --> HOST
```

O acoplamento mais forte está no triângulo **shadow ↔ descriptor ↔ host**:
o tempo de vida de uma cópia depende de slots de descritor (`kept`) e de
listas; a coerência depende do relay; o relay depende dos snapshots.

---

## 3. Gargalos estruturais

### G1. Uma cópia física por faixa de endereço virtual, não por página física
**[código]** `shadow::loose` e `shadow::lookup` nomeiam cópias por
`(endereço virtual, tamanho)`. O título mostra a mesma página física em
várias vistas (`watch.rs` documenta isso), e cada vista ganha cópia própria.
Faixas diferentes da mesma memória também (sobreposição de até 1,7 GB no
grid de 1 MiB **[medido]**). Root views sem tamanho sempre ocupam 4 MiB:
**[medido]** 2,3–2,5 GB das janelas.

### G2. A coerência é mantida por CPU, em lote, a cada submissão
**[código/medido]** Toda faixa que um shader declara escrever leva snapshot
(230 MB/frame), comparação após a GPU e merge na memória do título. O
copy-back é ansioso: acontece mesmo que a CPU nunca leia o resultado. O
título espera essas submissões no present (180–440 ms/frame **[medido]**).

### G3. "Ranges done with" domina o copy-back
**[medido]** Em todas as seis execuções, a etapa `landing: ranges done with`
(`Shadow::copy_back_done` para cada faixa de cada voo, `host.rs`) é 65–87%
do tempo de landing do relay:

| Execução | Landing médio (mundo) | "ranges done with" |
|---|---|---|
| memory-audit (antes dos snapshots sob demanda) | 233 ms | 169 ms (73%) |
| snapshot-on-demand | 688 ms | 394 ms (57%) |
| gpuro | 247 ms | 172 ms (70%) |
| windows-bar | 456 ms | 378 ms (83%) |
| allocator-trim | 268 ms | 175 ms (65%) |
| list-probe | 580 ms | 506 ms (87%) |

**[hipótese]** O custo está na devolução e liberação dos snapshots
(`give_back`: ordenação do pool e liberação de regiões grandes com
`VirtualFree`), possivelmente agravado por disputa do lock `pending` com a
thread de submissão. Existia antes da minha mudança de snapshots
(memory-audit), então é estrutural. Precisa de sub-timer (fase 0).

### G4. Tempo de vida dos recursos preso aos descritores
**[código]** `HostHeap::kept` guarda uma referência forte por slot (dezenas
de milhares). Um recurso só morre quando o título reescreve o slot. Correto
para evitar page fault (shader indexa o heap), mas transforma janelas
transitórias em memória permanente: **[medido]** 3,3 GB de janelas presas a
slots. O sistema não tem noção de quais slots a GPU ainda pode ler.

### G5. Page pool incompatível com zero-copy
**[código]** Sem `VICTORY_PAGE_POOL_FILE`, o pool é `SEC_RESERVE`, que
`OpenExistingHeapFromFileMapping` recusa (`0x80070057` no probe da RX 6600
**[medido]**). Com o switch, as seções são de arquivo (comprometidas por
definição), mas **não foi testado** se o driver as abre como heap. O
`inplace.rs` recusa toda memória de vista ("view memory turned down").

### G6. Muitas alocações D3D12 individuais
**[medido]** Até o fim de uma execução: ~6.600 shared buffers, ~3.200 upload,
~1.900 card buffers criados; ~5.300 CUSTOM L0 vivos (4,3 GB). Cada janela e
cópia é um `CreateCommittedResource` próprio. O mapa de memória mostra
7,0–7,6 GB write-combined em blocos de 32/64/128 MB; a origem ainda está em
aberto (linha `write-combined by owner`, `dddb902`).

### G7. Tradução de descritores por cópia de bytes
**[medido]** `sync_heaps` 47–172 ms/frame (até 730 mil slots examinados);
passada de views do heap 24–131 ms. O título escreve descritores como bytes
na memória; o host precisa espelhar cada um em descritor D3D12.

### G8. Draws descartados por pipeline ausente
**[medido]** Até 3.850–4.974 draws/frame descartados "without a host
pipeline (0 being made)". Isso é fidelidade, não desempenho, mas afeta
qualquer comparação de FPS: frames com menos trabalho parecem mais rápidos.

---

## 4. Respostas às perguntas da missão

1. **Representação da memória unificada:** espelho por cópia, com
   rastreamento de escrita nos dois sentidos (seção 2). A GPU nunca lê a
   memória do título, exceto com `VICTORY_INPLACE` (hoje só memória privada
   comprometida inteira).
2. **Por que tantas cópias:** G1 (por endereço virtual e por faixa), G4
   (presas a descritores), cópias de buffer inteiras na primeira view, três
   cópias por buffer na VRAM, staging de textura, snapshots.
3. **Page pool segmentado:** seção 5.2.
4. **Eliminar snapshots/copy-back:** com zero-copy a GPU escreve a memória
   do título; não há o que comparar. O código já pula isso para cópias
   in-place (`place.is_some()` em `gpu_writes`, `writing`, `copy_back_with`).
5. **Desacoplar tempo de vida dos descritores:** seção 5.3.
6. **Sincronização por dependências reais:** seção 5.4.
7. **Menos recursos D3D12:** seção 5.5.
8. **Alternativa ao shadow buffer:** sim, seções 5.1–5.2 (in-place) e 6
   (alternativas).
9. **Técnicas de outros emuladores:** seção 7.
10. **Preservar / refatorar / substituir:** seção 9.

---

## 5. Arquitetura proposta

### 5.1 Princípio: a memória do título é a memória da GPU

Todo buffer e janela que hoje vira `Shadow` com cópia passa a ser, quando
possível, um **buffer placed num heap aberto sobre a própria memória do
título**. As cópias de hoje (`shared_buffer`, CUSTOM L0) já estão na RAM do
sistema e são lidas pela GPU via PCIe; o in-place não piora a banda, só
remove a cópia.

Dois tipos de heap:

| Tipo | Origem | Sobrevive a remap de vista? | Uso |
|---|---|---|---|
| **Heap de seção** | `OpenExistingHeapFromFileMapping(segmento)` | Sim (o heap é a seção) | Buffers e janelas cujas páginas são uma corrida contígua de um segmento |
| **Heap de vista / parte** | `OpenExistingHeapFromAddress1(endereço, tamanho)` | Não: precisa ser liberado antes do remap | Páginas físicas espalhadas numa faixa virtual; memória privada |

O `inplace.rs` já implementa os dois (`From::Section`, `From::Part`) e o
census já distingue "one run of a section" de "scattered pages".

### 5.2 Page pool segmentado

Hoje: até 4 seções grandes, uma de 4,17 GB.

Proposta:
- `XMemAllocatePhysicalPages` passa a distribuir as páginas por
  **segmentos de 64 MiB** (tamanho a calibrar), cada um uma seção própria.
- Cada segmento é **comprometido** (`SEC_COMMIT` no pagefile, ou arquivo
  esparso se o driver aceitar; ver fase 0), mas só é criado quando a
  primeira página dele é entregue ao título.
- O GPU abre um heap por segmento **sob demanda** (primeira cópia que cairia
  nele) e o fecha quando nenhum recurso placed o usa.
- `MakeResident`/`Evict` por segmento, para não fixar 4,7 GB na RAM de uma
  vez.

Por que segmentar:
- Residência: heap de memória do sistema residente fixa as páginas físicas
  dele. Um heap de 4,17 GB inteiro fixaria tudo **[hipótese de driver]**.
- Commit: com `SEC_COMMIT` no pagefile, a seção inteira é cobrada no
  commit. Segmentar cobra só o que foi entregue ao título.

Contrapartidas:
- Um buffer do título que atravessa dois segmentos não cabe num único
  placed resource. Fica com cópia, ou o alocador de páginas passa a
  entregar corridas contíguas dentro do mesmo segmento (preferível).
- `map_alias` e as vistas continuam iguais: o heap é da seção, não da vista.

### 5.3 Tempo de vida dos recursos

Regra nova: **um descritor referencia um recurso de vida longa**.

- Buffers in-place: o descritor aponta para o buffer placed do segmento.
  Vários slots compartilham poucos objetos grandes. O `kept[slot]` passa a
  segurar o segmento, que só morre quando o título libera a memória
  (`title_memory_freed`, `XMemFreePhysicalPages`). G4 deixa de existir para
  esse tráfego.
- Cópias que continuarem existindo (texturas, buffers na VRAM): ganham uma
  **geração** e um registro do último frame em que podem ter sido lidas
  (tabela usada por draw, ou passada de heap). Um slot sem leitura por N
  frames troca o recurso por um descritor nulo e entra na fila para ser
  refeito (como `VICTORY_EVICT_SHOWN` do VIctory-cycle-vi faz para texturas).
  A liberação segue a fence já existente (`retire`).

### 5.4 Sincronização

Com in-place, a GPU escreve direto na memória do título:
- Não há snapshot, comparação nem merge para essas faixas.
- A visibilidade para a CPU segue os fences do próprio título: a CPU só lê
  depois de esperar o fence, como no console.
- O relay continua só para o que tiver cópia.

Pontos que precisam de cuidado:
- **Write-watch não vê escrita da GPU** **[medido no probe]**. Caches que
  dependem dele (staging de texturas, outras cópias da mesma memória)
  precisam de um **journal de escritas da GPU**, alimentado pelas escritas
  declaradas (que já existem), para invalidar.
- **Remap de vista com heap de vista aberto:** precisa esperar a GPU terminar
  com esse heap antes de liberar (`in_place_let_go` + fence). Se o título
  remapear com frequência, o heap de vista vira fonte de espera; por isso o
  heap de seção é preferido.
- **VirtualFree/VirtualProtect do título em memória privada aberta:** falha
  enquanto o heap existir. Já liberamos antes do free (`c074530`); falta
  esperar a GPU quando houver submissão em voo usando o heap (o
  VIctory-RDNA tem `title_memory_releasing` com essa verificação).

### 5.5 Menos objetos D3D12

- In-place: um heap por segmento e um buffer placed por segmento (ou por
  corrida), em vez de milhares de committed resources.
- Cópias restantes: subalocação em blocos (como já fazem `pool.rs` para
  texturas e staging), não um `CreateCommittedResource` por janela.
- Pool de listas ociosas dimensionado pelo uso real (~150), não 512.

### 5.6 Buffers quentes na VRAM

PCIe 4.0 x8 na RX 6600 limita a leitura da RAM do sistema. Buffers muito
lidos e pouco escritos pela CPU continuam com cópia na VRAM
(`card_for`, comparação por hash na GPU). A escolha passa a ser por medida
(bytes lidos por frame pela GPU, bytes escritos pela CPU), não por tamanho
fixo (`VICTORY_CARD_BUFFERS_MIN_MB`).

---

## 6. Alternativas

| Alternativa | Vantagens | Desvantagens | Riscos |
|---|---|---|---|
| **A. In-place com page pool segmentado** (proposta) | Remove cópias, refresh, snapshot, copy-back e o problema de descritores para buffers/janelas; reaproveita `inplace.rs` | Exige mudar o alocador de páginas físicas; residência por segmento; texturas não se beneficiam | Driver pode recusar seção de arquivo; residência pode fixar páginas; PCIe para dados muito lidos |
| **B. Cópias com download sob demanda** (estilo Xenia/yuzu) | Mantém o modelo atual; elimina copy-back que ninguém lê: faixas escritas pela GPU ficam "da GPU" e só voltam quando a CPU toca (fault) | Ainda há cópias e memória duplicada; acessos do kernel (ReadFile, DirectStorage) não geram fault | Corrupção sutil se algum leitor escapar das guardas; merge com escritas concorrentes do título |
| **C. Cache por página física** (dedupe de vistas) | Uma cópia por página física, independente de quantas vistas; resolve G1 | Buffers precisam de endereços contíguos no host; páginas espalhadas exigem indireção nos shaders (como `memory.rs` faz para raios) | Mudança grande no tradutor de shaders |
| **D. Escrever descritores RDNA2 do título direto no heap host** | Eliminaria `sync_heaps` na RX 6600 (mesma família) | Fora da especificação D3D12; formato opaco e dependente de driver | Perda de dispositivo; não portável. Rejeitada |
| **E. Manter cópias, só ajustar retenção** (o que vinha sendo feito) | Baixo risco | Ganhos marginais medidos | Não resolve G1–G4 |

Recomendação: **A como direção, com B como fallback** para o que não puder
ser in-place. C só se o census mostrar que a maior parte é de páginas
espalhadas.

---

## 7. Técnicas de outros projetos aplicáveis

| Projeto | Técnica | Aplicação aqui |
|---|---|---|
| Xenia (Xbox 360, D3D12) | Toda a memória física num único buffer de GPU ("shared memory"), opcionalmente reserved resource com tiles comprometidos sob demanda; uploads por página com watch de escrita; escritas da GPU (memexport) marcam faixas e invalidam o lado CPU | Modelo de "uma cópia por memória física" (C); journal de escritas da GPU (5.4). Tiles sobre heaps abertos removem o dispositivo (`inplace.rs`), então tiles só sobre heaps nossos |
| yuzu / Ryujinx (Switch) | Buffer cache com rastreamento por página de 4 KiB; buffers sobrepostos são unidos num só (join overlap); download da GPU só quando a CPU precisa; staging em anel | Unir janelas sobrepostas (G1); download sob demanda (B); staging em anel no lugar de buffers individuais |
| RPCS3 / Dolphin | Escrita de render targets para a RAM do console só quando acessada (fault) ou explicitamente pedida | B, para alvos que o título raramente lê |
| vkd3d-proton / DXVK | Subalocação de recursos em blocos grandes; placed resources | 5.5 |
| Forks VIctory (GPLv3) | Vice-Tay: caches dimensionados pela fatia de RAM da GPU; VIctory-cycle-vi: `EVICT_SHOWN`, `SKIP_BROKEN_LISTS`, `ALLOCATOR_TRIM`; VIctory-RDNA: `title_memory_releasing`, batching de descritores; Victory-4080Super: `GPURO_SPLIT` (sem efeito neste título) | 5.3, 5.4, G7 |

---

## 8. Plano de migração incremental

Cada fase fica atrás de uma variável de ambiente, com o caminho antigo
preservado, e só avança com A/B controlado.

### Fase 0 — medições que decidem (só diagnóstico)
1. **Census do in-place:** rodar `inplace-probe` e enviar as linhas
   `census, ...` (30 s e 150 s). Dizem quantos MB de cópias são memória
   privada, vista de corrida contígua ou páginas espalhadas. Decide quanto
   A cobre.
2. **Linha `memory map, write-combined by owner`** (`dddb902`): quanto dos
   7 GB é nosso.
3. **Probe de seção de arquivo:** estender `VICTORY_INPLACE_PROBE` para
   abrir com `OpenExistingHeapFromFileMapping` uma seção sobre arquivo
   esparso (como `sparse_physical_section`) e medir: aceitação, tempo,
   working set antes/depois de `MakeResident`, e leitura/escrita pela GPU.
4. **Sub-timers em `copy_back_done`:** separar `Flights::done`, espera do
   lock `pending`, `give_back` (ordenação, liberação). Decide G3.
5. **Frequência de remap** (`XMemMapPhysicalPages` por frame e bytes).
   Decide se heap de vista é viável.

### Fase 1 — corrigir G3 (ganho rápido, independente do resto)
Conforme o sub-timer: devolver snapshots sem ordenar o pool a cada vez
(pool por classe de tamanho), liberar memória fora do caminho do relay
(thread de limpeza), e não reter o lock `pending` durante a devolução.

### Fase 2 — page pool segmentado (`victory-hle`)
`XMemAllocatePhysicalPages` em segmentos de 64 MiB, comprometidos sob
demanda; páginas contíguas preferidas dentro de um segmento. Sem mudança no
GPU ainda. Validar: mesmo comportamento do jogo, commit e working set.

### Fase 3 — heaps de seção (`victory-gpu`)
`inplace::place_for` aceita memória de vista quando a faixa é uma corrida
de um segmento; abre heap por segmento sob demanda; `shadow::lookup` e
`shadow::loose` devolvem `Shadow::placed`. Residência por segmento.
Journal de escritas da GPU para invalidar staging de texturas.

### Fase 4 — memória privada in-place com segurança
Liberação do heap antes de `VirtualFree`/`VirtualProtect` esperando a GPU
quando necessário (porte do `title_memory_releasing` do VIctory-RDNA).

### Fase 5 — tempo de vida das cópias restantes
Geração e último uso por slot; despejo de slots não lidos (5.3);
subalocação das cópias restantes em blocos.

### Fase 6 — download sob demanda para o que ainda tiver copy-back (alternativa B)
Só se, depois das fases 3–4, o copy-back ainda for relevante.

---

## 9. Preservar, refatorar ou substituir

| Componente | Decisão | Motivo |
|---|---|---|
| `watch.rs` (write-watch, guardas, journal) | Preservar | Necessário para o que continuar com cópia e para texturas |
| `inplace.rs` | Refatorar e promover a caminho principal | Já tem as duas aberturas, census e testes |
| `shadow.rs` BUFFERS/LOOSE/EXACT | Refatorar: in-place primeiro, cópia como fallback | G1, G4 |
| Snapshots, `copy_back_with`, `land.rs` | Preservar para o fallback; reduzir ao que não puder ser in-place | G2 |
| `copy_back_done` / `give_back` | Refatorar já (fase 1) | G3 |
| `descriptor/host.rs` `kept` | Refatorar: gerações e último uso | G4 |
| `descriptor.rs` `sync_heaps` | Preservar; portar batching do VIctory-RDNA depois | G7 |
| `texture.rs` / `pool.rs` | Preservar; journal de escritas da GPU | Layout do console impede zero-copy |
| `residency.rs` | Refatorar: orçamento por segmento e fatia da GPU | Hoje só reage |
| `xmem.rs` page pool | Substituir alocação por segmentos | G5 |
| Pool de listas (`list.rs`) | Ajustar tamanho | ~500 MB em 275 listas ociosas [medido] |

---

## 10. Arquivos e funções a alterar

| Fase | Arquivo | Funções |
|---|---|---|
| 0 | `inplace.rs` | `probe` (seção de arquivo), census (sem mudança) |
| 0–1 | `shadow.rs` | `copy_back_done`, `give_back`, `pooled`, `Flights::done` |
| 0–1 | `host.rs` | trecho `landing: ranges done with` (sub-timers) |
| 2 | `victory-hle/src/modules/xmem.rs` | `XMemAllocatePhysicalPages`, `sparse_physical_section`, `Section`, `XMemFreePhysicalPages`, tabela de páginas |
| 3 | `inplace.rs` | `place_for`, `place_part`, `open`, `title_memory_section`, `title_memory_view`, `cover` |
| 3 | `shadow.rs` | `lookup`, `loose`, `Shadow::placed`, `in_place_let_go` |
| 3 | `texture.rs`, `watch.rs` | invalidação por journal de escritas da GPU |
| 3 | `residency.rs`, `host.rs` | residência por segmento (`resident`, `not_resident`) |
| 4 | `xmem.rs`, `inplace.rs` | `title_virtual_free`, `title_memory_freeing` com espera de fence |
| 5 | `descriptor/host.rs`, `draw.rs` | `keep`, `kept_in`, `mirror`, `heap_buffer_pass`, despejo de slots |
| 5 | `host.rs` | `shared_buffer` subalocado |

---

## 11. Estimativas

Só com base nos números medidos; dependem da fase 0.

**Memória**
- Teto do ganho de A: as cópias host vivas, **4,1–4,5 GB** na fatia da GPU
  e no commit (CUSTOM L0 é memória comprometida do processo). A fração real
  é a parte que o census mostrar como "privada comprometida inteira" ou
  "corrida de uma seção".
- Snapshots e pool deles: hoje ~0 retidos por pressão, mas 15–58 GB
  comprometidos de novo por execução **[medido]**; somem para faixas in-place.
- Os 7 GB write-combined: depende da linha `write-combined by owner`.
  Se for nossa, o ganho de A aparece ali também.
- Pool de listas ociosas: ~230 MB (de 512 para ~150 listas).

**Processamento (por frame, no mundo)**
- Copy-back: 250–580 ms na thread relay **[medido]**. Fase 1 ataca os
  65–87% de "ranges done with" sem mudar arquitetura. A remove o resto para
  faixas in-place.
- Snapshots: 41–50 ms na thread de submissão **[medido]**; somem para
  faixas in-place.
- O título espera 180–440 ms/frame no present pelas submissões; parte disso
  é o copy-back. A GPU tem folga (10–44% ocupada) para absorver leituras via
  PCIe.
- Não dá para prometer FPS: os draws descartados por pipeline ausente (G8)
  e a carga diferente entre execuções impedem uma estimativa honesta.

---

## 12. Estratégia de testes

- **Replay de frame** (`docs/replay.md`, `VICTORY_RECORD`): capturar um
  frame e rodar com cópia e com in-place; comparar pixels
  (`replay/play/pixel.rs`) e divergências (`replay/play/diverge.rs`).
- **Testes unitários** (como os que `inplace.rs` já tem): GPU escreve →
  CPU lê após fence; CPU escreve → GPU lê na próxima submissão sem refresh;
  página vista em dois endereços; remap durante voo; `VirtualFree` com heap
  aberto.
- **Coerência no jogo:** para cada fase, `legacy-memory` × nova, mesma cena,
  180 s; procurar artefatos, `DEVICE_REMOVED`, texturas pretas, geometria
  faltando.
- **Book de memória** (`book.rs`, `VICTORY_SLOT_CHECK=1`): slots que apontam
  para memória já liberada.
- **Métricas por fase:** memória privada, commit, fatia da GPU, working set,
  landing, snapshots, preparação, espera no present, draws descartados.

---

## 13. Pontos para decisão conjunta

1. Aprovar A como direção e B como fallback.
2. Autorizar a fase 0 (só diagnóstico: probe de seção de arquivo e
   sub-timers), que exige pequenas mudanças em código de diagnóstico.
3. Decidir se a fase 1 (G3) entra antes da fase 2, por ser independente.
4. Tamanho de segmento inicial (64 MiB proposto).
5. Como tratar G8 (pipelines ausentes) para que as comparações de FPS sejam
   válidas.
