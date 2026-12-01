# Auditoria de memória do VIctory (RX 6600, 16 GB)

Levantamento feito lendo o código (`victory-gpu`, `victory-hle/xmem`), sem
logs novos. Cada item cita a função e a linha de log que mede o seu tamanho.

## Resumo: por que o uso é tão alto

O VIctory emula a memória unificada do console **copiando**. Cada byte que a
GPU lê existe uma vez na memória do título e de novo numa cópia host. Para
texturas e buffers que vão para a VRAM, também existe uma terceira cópia na
RAM do sistema. Além disso, o tempo de vida das cópias segue os slots de
descritor e não o uso real da GPU, e as políticas de retenção foram
calibradas para máquinas com 32 GB.

| Dado do título | Cópias mantidas pelo host | Onde | Quando é liberado |
|---|---|---|---|
| Memória do título (privada ou pool de páginas) | 1× RAM | `xmem::XMemVirtualAlloc`, `XMemAllocatePhysicalPages` | quando o título libera |
| Buffer do título lido pela GPU | +1× RAM (buffer inteiro, arredondado a 64 KiB); se for para a VRAM: +staging na RAM, +VRAM, +"before" na VRAM | `shadow::lookup`, `card_for`, `Host::shared_buffer` | só quando o título destrói o buffer (`shadow::unregister`). Não há varredura por ociosidade. |
| Memória fora de buffers | +1× RAM em janelas de 4 MiB inteiras | `shadow::loose` | `shadow::let_go_idle`, só se nenhum slot segurar o buffer |
| Textura preenchida pelo título | +1× RAM (staging destilado, tamanho da textura), +VRAM | `texture::staging`, `pool::STAGING` | `texture::let_go_idle`: só após ficar sem uso. Uma textura amostrada todo frame mantém a staging para sempre. |
| Intervalos escritos por shader | snapshot por submissão (235 MB/frame) + pool de até 512 MiB | `Shadow::writing`, `shadow::give_back` | pool fixo |
| Views desalinhadas | cópia exata, até 256 × 64 MiB | `shadow::exact` | só quando passa de 256 |

## Falhas encontradas

### 1. Staging de texturas é mantida enquanto a textura é amostrada
- `texture.rs` (por volta da linha 773): toda lista que amostra a textura grava
  `staging.used`. Com isso, `let_go_idle` nunca libera a staging de uma
  textura visível, mesmo que ela não mude há minutos.
- A staging só é necessária entre o destilamento e a cópia para a VRAM. Para
  detectar mudanças basta `Last` (hash ou `asked`), não os bytes.
- O próprio código registra 2.246 stagings com 2,1 GB (run 24).
- Exceção que depende dos bytes: níveis sob demanda que ficaram sem tiles
  (`staging.waiting`) são reenviados a partir da staging.
- **Medida:** linha `memory: ... staging of textures: N alive X MB`.

### 2. Cópias de buffers do título nunca expiram
- `shadow::lookup` copia o buffer inteiro na primeira view, mesmo que a view
  leia poucos KB. A cópia vive até `unregister`.
- Para buffers na VRAM existem três cópias: staging da CPU (RAM), VRAM e
  "before" (VRAM, para a comparação na GPU).
- **Medida:** `host copies of title memory: N alive X MB` menos as janelas;
  linhas `large buffer copied to the host` (≥ 16 MiB).

### 3. Slots de descritor seguram recursos indefinidamente
- `HostHeap::kept` guarda uma referência forte por slot (dezenas de milhares
  de slots). Um recurso só morre quando o título reescreve o slot.
- O motivo é real (o shader pode ler um slot antigo; um recurso liberado vira
  page fault e perda de dispositivo). O efeito são janelas de cerca de 3 GB
  presas (3.084 de 3.108 MiB referenciadas por descritores).
- Hoje não existe "geração" de slot: o código não sabe se a GPU ainda lê
  aquele slot.

### 4. Retenção calibrada para 32 GB
- `keep_freed()` está ligado por padrão. Ele guarda objetos liberados para
  evitar page faults de leituras fora da view: janelas e stagings por 5 min
  com ≥ 12 GiB livres, 1 GiB de scratch (`SPARE_KEPT`), blocos de textura
  abaixo de 85% da VRAM.
- Isso protege contra erros de leitura do tradutor. Mantém memória viva em
  vez de corrigir a causa.
- `shadow::give_back`: até 512 MiB e 1.024 vetores de snapshot.
- `residency::has_upload_reserve`: os comentários citam "32 GiB hosts".

### 5. Granularidade das janelas
- Janelas de 4 MiB inteiras. Na run 65 foram 3.236 MB de janelas e 1.988 MB
  copiados de fato. O grid fino reduz o desperdício, mas cria sobreposição
  (ver `memory-windows.md`).

### 6. Controle reativo
- `residency` só reage à margem de commit (soft, hard, crítico). Não existe
  um orçamento total de memória do host dividido entre texturas, cópias,
  janelas e snapshots.

### 7. O que não fica claro pelo código
- Os heaps D3D12 de sistema (CUSTOM L0, UPLOAD) são alocados pelo driver. Não
  está confirmado se entram na "memória privada" do processo, porque
  `process_memory` lê `PrivateUsage`. O commit do sistema (39 GB) é bem maior
  que a memória privada (16–18 GiB). A diferença pode estar nesses heaps.
- **Para confirmar:** comparar `made so far: ... shared buffers X MB` e os
  recursos vivos com a diferença entre o commit do sistema e a memória privada.

## Ordem sugerida de correção

1. **Liberar a staging de texturas depois do upload concluído** (fence),
   mantendo `Last` para detectar mudanças. Reutilizar blocos de `pool::STAGING`
   na próxima mudança. É o maior ganho provável de RAM com o menor risco de
   coerência.
2. **Varredura de cópias de buffers do título ociosas**, pela mesma regra das
   janelas (nenhuma lista, nenhum slot, N frames sem uso). Para buffers na
   VRAM, liberar a staging da CPU quando não houver escrita do título.
3. **Gerações de slot:** registrar o último frame em que a GPU pôde ler cada
   slot (tabela usada ou passada de heap). Um slot sem leitura por N frames
   pode trocar o recurso por um nulo, liberando janelas e cópias. Exige cuidado
   com shaders que indexam o heap inteiro.
4. **Escalar as retenções pela RAM real:** `SPARE_KEPT`, o pool de snapshots e
   `keep_freed` proporcionais à RAM física, não a constantes.
5. **Zero-copy (`VICTORY_INPLACE`):** é a correção estrutural. Hoje cobre só
   memória privada comprometida inteira, porque o pool de páginas é
   `SEC_RESERVE`. Depende do probe na RX 6600.

---

## Implementado (branch perf/list-reuse-fix)

Cada mudança tem uma variável de ambiente para desligá-la. O perfil
`legacy-memory` de `scripts/play-max-perf-exp.ps1` desliga todas de uma vez.

| Commit | Item | Desliga com | Linha de log |
|---|---|---|---|
| 0b29a99 | 1. Staging de texturas devolve memória depois do upload | `VICTORY_STAGING_RELEASE=0` | `staging buffers of unchanged textures that gave their memory back` |
| 62d7e1a | 2. Cópias de buffers ociosas liberadas | `VICTORY_BUFFER_SWEEP=0` | `copies of title buffers let go as idle` |
| 4d09980 | 3. Janelas de memória liberada pelo título; slots anulados | `VICTORY_FREED_WINDOWS=0` | `windows over memory the title freed` |
| f332e9a | 4. Snapshots, cópias exatas e blocos de staging ∝ RAM | (sem variável) | `snapshot buffers kept`, `memory in blocks` |
| (próximo) | Snapshots com commit sob demanda; sem abort imediato | `VICTORY_SNAPSHOT_COMMIT_ALL=1` (commit total, como antes) | `snapshots: N granules ... committed`, `commits refused`, `waits for commit` |
| c074530 | 5. In-place: heaps liberados antes do VirtualFree do título | `VICTORY_INPLACE` (desligado por padrão) | `the title's VirtualFree failed`, linha do in-place |

### Sequência de teste sugerida (mesma cena, ~180 s cada)
```powershell
.\scripts\play-max-perf-exp.ps1 -Exe $exe -Profile legacy-memory
.\scripts\play-max-perf-exp.ps1 -Exe $exe -Profile baseline
.\scripts\play-max-perf-exp.ps1 -Exe $exe -Profile inplace-probe
.\scripts\play-max-perf-exp.ps1 -Exe $exe -Profile inplace1   # só se o probe aceitar
```
Comparar entre `legacy-memory` e `baseline`: pico de memória privada,
margem de commit, `host copies of title memory`, `staging of textures`, FPS e
artefatos visuais.

## Portes de outros forks (GPLv3)

| Commit | Origem | Mudança | Desliga/liga |
|---|---|---|---|
| 14f7109 | Diagnóstico do TaynanGT/Vice-Tay d7dd084 (#1520) | Admissão também pelo orçamento non-local do DXGI (RAM que a GPU pode usar, ~metade da RAM) | `VICTORY_SHARED_GUARD=0` desliga |
| 4258711 | arnoudstorm/VIctory-cycle-vi 01cfad5 | Lista que fica sem memória no `Close` sai da submissão | `VICTORY_SKIP_BROKEN_LISTS=1` (ligado em `play-max-perf.ps1`) |
| ba905b1 | jzvgrow-dot/Victory-4080Super 0573268 | Memória GPU-somente-leitura sai das escritas declaradas (sem snapshot/copy-back) | `VICTORY_GPURO_SPLIT=1` (perfil `gpuro`) |
| — | XaviFortes/VIctory-RDNA 4e3a4d2 | Cópias de descritores em lote (+55% FPS relatado) | Não portado: 16 conflitos com recursos desta árvore (tabela de strides, slots nulos); precisa de compilação para portar com segurança |
