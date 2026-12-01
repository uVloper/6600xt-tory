## Resultado — GPURO / Shared Guard (66f6e99)

Execução concluída normalmente em 151,79 segundos.

Exit code: 0x00000000.

Comparação Snapshot On-demand → GPURO:

- FPS mediano sob carga gráfica: 1,4 → 2,3.
- Último FPS registrado: 0,6 → 6,4.
- Frametime mediano: 722,6 → 428,6 ms.
- Preparação mediana: 530,8 → 336 ms.
- Readback mediano: 395,3 → 157,5 ms.
- Pico de memória privada: 18,74 → 18,30 GiB.
- Pico de janelas: 4284 → 3772 MB.
- Sobreposição máxima: 760 → 332 MB.
- Command lists criadas: 580.
- Nenhuma command list descartada pelos três contadores.
- Nenhuma falha E_OUTOFMEMORY.
- Nenhuma tentativa de recuperação D3D12.
- Nenhuma command list quebrada descartada.
- Nenhuma falha de commit de snapshots.
- Margem mínima de commit: 278,73 MiB.

IMPORTANTE: todas as 25 amostras apresentaram:

`declared GPU writes cut as memory the GPU only reads: 0 0 MB (VICTORY_GPURO_SPLIT)`

Portanto, não atribuir o ganho ao GPURO. O mecanismo não registrou nenhuma redução de intervalos.

Investigar:

1. Se VICTORY_GPURO_SPLIT está chegando ao processo.
2. Quantidade de chamadas gpuro::noted.
3. Distribuição dos bits de proteção recebidos.
4. Quantidade e tamanho das regiões classificadas como GPU read-only.
5. Interseção dessas regiões com os intervalos de escritas declaradas.
6. Possíveis perdas de classificação durante remapeamentos e desalocações.

Última amostra de memória DXGI:
- VRAM: 5241 MB utilizados de 7379 MB de orçamento.
- Memória compartilhada: 6614 MB utilizados de 7322 MB de orçamento.
- 3280 MB de janelas referenciadas por descritores.
- 2460 MB de janelas solicitadas sem comprimento.
- 233,2 MB de snapshots por frame.

Snapshots: 934727 granules comprometidos, 58420 MB acumulados durante a execução. Não confundir volume acumulado com memória simultaneamente comprometida.

O Shared Guard pode ter contribuído para evitar as falhas anteriores, mas precisa de A/B controlado.

Próximas prioridades:
- Corrigir ou diagnosticar GPURO.
- Portar o descriptor batching do VIctory-RDNA, resolvendo os conflitos com segurança.
- Continuar o desenvolvimento do zero-copy.
- Investigar os pipelines host ausentes.
- Preservar as correções de reutilização de command lists.

Não alterar Windows, pagefile, resolução ou qualidade gráfica.

As cargas gráficas dos testes não foram idênticas. Não declarar ganhos definitivos de FPS sem benchmark controlado.
