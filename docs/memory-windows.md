# Janelas auxiliares (shadow windows): análise e mudanças

## Como as janelas são criadas
- `shadow::lookup` → `shadow::loose(address, end, unsized_ask, any)` cria
  uma cópia host ("janela") da memória do título fora de buffers.
- Chave da janela: `(start, len)` em `LOOSE`. A chave vem só do pedido
  (`window_of` no grid `VICTORY_WINDOW_KB`), exceto em `find_any` (draws),
  que reaproveita qualquer janela que contenha o pedido (`holder`).
- Pedidos sem tamanho (`find(a, 1)`, root views) usam sempre a célula de
  4 MiB, ou a cauda (`tail_of`) com `VICTORY_WINDOW_TAILS=1`.

## De onde vem a sobreposição (1.755 MB no grid1024)
1. `find` (slots de descritor, `descriptor/host.rs` `buffer_copy`,
   `buffer_srv`, ...) nomeia a janela pelo próprio intervalo. Faixas
   distintas da mesma memória (ex.: [0,2M) e [1M,2M)) geram janelas
   distintas, cada uma com cópia própria.
2. Pedidos sem tamanho criam a janela da célula de 4 MiB inteira, que
   se sobrepõe a todas as janelas de 1 MiB da mesma célula.
3. No grid de 4 MiB (baseline) há uma janela por célula e a sobreposição
   é praticamente zero. O custo ali é outro: a célula inteira é alocada
   mesmo que o título leia pouco dela (corrida 65: 3.236 MB de janelas,
   1.988 MB copiados).

## Por que não basta usar `holder` em `find`
`buffer_copy` procura a janela de novo pelo mesmo pedido para atualizá-la.
Se a resposta mudar (surgiu uma janela maior), o slot continua mostrando
a janela antiga e ninguém a atualiza: dado obsoleto na GPU.

## Mudança: janelas "sticky" (`VICTORY_STICKY_WINDOWS=1`)
- Só em grids finos e só para pedidos com tamanho de `find`.
- O pedido usa a janela mais longa que já o contém (`holder`), e a
  escolha fica registrada em `STICKY` enquanto a janela existir. Repetir
  o pedido devolve sempre a mesma janela.
- `let_go_idle` só remove uma janela quando nenhum slot e nenhuma lista
  segura o buffer (`references == 1`). A entrada em `STICKY` sai junto,
  sob o lock de escrita de `LOOSE`. Ordem de locks: `LOOSE` → `STICKY`.
- A coerência não muda: cada janela continua sendo atualizada pela lista
  que a vincula. Só deixam de existir cópias repetidas.

Riscos a observar:
- `STICKY` cresce com o número de pedidos distintos cujas janelas seguem
  vivas.
- Uma janela com início diferente pode exigir mais cópias exatas
  (`view_home`/`EXACT`) para views com stride que não divide o deslocamento.

## Próximas linhas (não implementadas)
- Grid de 4 MiB com backing parcial: hoje a célula toda é comprometida.
  Recursos reservados (tiles de 64 KiB) só servem para buffers DEFAULT,
  e as janelas são escritas pela CPU. Exigiria um staging separado.
- Readback (94,7 ms em uma amostra) e preparação (137,8 ms): falta dividir
  esse tempo por função antes de alterar código.

---

# Rodada 2 (após grid1024-sticky)

## 1. Volta das recriações de command lists (811 → 2.661)
- `critical_commit()` (residency.rs) liga com margem de commit < 1.536 MiB.
  Os dois testes ficaram abaixo disso (859 e 492 MiB).
- Antes do commit 221e9f3, isso reduzia o pool ocioso para 192 listas,
  e `sweep()` descartava listas a cada segundo. Uma lista descartada é
  recriada em um ou dois frames (~0,68 MB e custo de driver por lista).
- Mudança (221e9f3): só `E_OUTOFMEMORY` D3D12 reduz o pool. Contadores
  `LISTS_LET_GO` mostram o caminho real dos descartes.

## 2. Slots mostrando outra cópia (61 → 89)
- `draw::heap_buffer_pass` atualiza a cópia que `buffer_copy` acha agora.
  O slot segura a cópia de quando foi criado (`HostHeap::kept`). Se as
  duas diferem, o shader lê dados obsoletos.
- Mudança (3084255): nesse caso, atualizar a cópia do slot
  (`shadow::shown_by`). `VICTORY_SHOWN_COPY=0` desliga.

## 3. Snapshots e comparação na CPU (235,7 MB/frame, 49,6 ms)
- `Shadow::writing` tira snapshot de cada intervalo declarado como escrito
  por shader, em cada submissão. Depois da GPU, `copy_back_with` compara
  cópia × snapshot para achar o que a GPU escreveu.
- Cópias na VRAM (`card_for`) não usam snapshot: a GPU compara por hash de
  64 KiB (`Host::card_back`).
- `VICTORY_CARD_BUFFERS_MIN_MB`: tamanho mínimo de buffer do título que
  vai para a VRAM. Padrão para orçamento ≤ 12 GiB (RX 6600): 16 MiB, teto
  512 MiB (`default_card_limits_mb`). Buffers de 1–16 MiB ficam no caminho
  de snapshot da CPU. A linha "shader writes looked for on the CPU" diz
  quantos MB/frame estão em cópias ≥ 1 MiB.
- A GPU ficou 56% ociosa na amostra. Levar a comparação para a GPU é
  coerente com o gargalo, mas o padrão não foi alterado: o teto de 512 MiB
  é ocupado por ordem de criação, e buffers pequenos podem tirar a vaga
  dos grandes. Falta o dado da linha acima.
- `VICTORY_KEEP_SNAPSHOTS=1` reaproveita snapshots entre submissões, mas
  supõe que nenhum shader escreve sem declarar. Não foi ativado.
- Janelas fora de buffers não podem ir para a VRAM com comparação (só
  `VICTORY_CARD_WINDOWS_MB`, sem comparação, porque nenhum shader declara
  escrita em janela).

## 4. Espera pelos registros dos descriptor heaps (32,8 ms)
- `descriptor::sync_heaps` roda numa thread própria (`sync_aside`), com
  rodadas antecipadas a cada 4 ms (`VICTORY_HEAP_SYNC_EARLY`). A
  submissão espera a rodada terminar ("waiting for the heaps' records").
- O trabalho já é paralelizado por páginas (`land::each_view`). Falta
  saber quantas páginas e slots por frame antes de mudar algo.

## 5. Readback (76 ms)
- É o mesmo caminho do item 3 (comparação e merge depois da GPU), mais os
  readbacks bloqueantes de memória da VRAM.
