## Resultado — Snapshot On-demand (f5dfbf3)

O novo sistema de snapshots com MEM_RESERVE e MEM_COMMIT em blocos de 64 KiB foi executado.

Resultados:
- Pico de memória privada: 18,74 GiB.
- Margem mínima de commit: 484,38 MiB.
- Duração: 125,36 segundos.
- 179.495 granules comprometidos, total acumulado de 11.218 MB.
- Zero commits recusados e zero esperas por memória dos snapshots nas amostras.
- Nenhuma repetição da falha fatal em Shadow::writing.
- 569 command lists criadas até a última amostra.
- 77 command lists liberadas em quatro trims de emergência registrados.

Novo crash:

```text
Exit code: 0x887A0005
D3D12 ran out of memory when recording a host command list.
0x8007000E
```

Foram registrados 4.656 avisos de falha de alocação de upload buffers e 1.528 de shared buffers.

O contador de tentativas de recuperação chegou a 6.191. Entre as 71 mensagens de retry efetivamente registradas, 25 indicaram recuperação e 46 falha.

Houve falhas em alocações de apenas 256 KiB.

Última amostra de memória:
- 5.119 MB em cópias host da memória do título.
- 4.284 MB em janelas auxiliares sobre 3.524 MB de memória do título.
- 760 MB de sobreposição.
- 4.264 MB de janelas referenciadas por descritores.
- 2.324 MB de janelas solicitadas sem comprimento.
- 2.821 MB em texturas host.
- 239,4 MB de snapshots por frame na última amostra desse diagnóstico.

Última amostra de desempenho:
- 0,6 FPS.
- Frametime de 1.753,7 ms.
- Preparação de 640,3 ms.
- Readback de 276 ms.
- GPU: 60,3 ms.
- 608 draw calls descartadas por ausência de pipelines host.

Prioridades:
1. Investigar a origem das milhares de alocações D3D12 malsucedidas.
2. Implementar controle de admissão e recuperação antes da saturação de memória, sem recriação excessiva de recursos.
3. Investigar a arquitetura de page pool segmentado compatível com zero-copy.
4. Reduzir as janelas auxiliares presas aos descritores.
5. Preservar a nova arquitetura de snapshots enquanto sua eficiência é validada por A/B.
6. Investigar o custo de preparação, readback e os pipelines ausentes.
7. Não continuar submissões inválidas após falhas de alocação de recursos essenciais.

O novo sistema de snapshots não apresentou a falha anterior, mas o OOM geral permanece. A economia estrutural de memória ainda não foi comprovada.

Não modificar Windows, pagefile, hardware ou qualidade gráfica.
