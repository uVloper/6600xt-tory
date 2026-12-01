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
