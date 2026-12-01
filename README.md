## Diagnóstico prioritário — 01/12/2026

### Hardware validado

AMD RX 6600 XT, RDNA2, 8 GB de VRAM e 16 GB de RAM.

### Zero-copy: compatibilidade comprovada

O inplace-probe confirmou:

- ID3D12Device3 e ID3D12Device13 disponíveis.
- OpenExistingHeapFromAddress: OK.
- OpenExistingHeapFromAddress1: OK.
- OpenExistingHeapFromFileMapping com SEC_COMMIT: OK.
- SEC_RESERVE: recusado, 0x80070057.
- Leitura e escrita direta pela GPU: OK.
- CPU consegue observar os dados escritos pela GPU.
- Write-watch não detectou nenhuma das 16 páginas escritas pela GPU no teste de cópia.
- Alinhamento: 65536 bytes.

Microbenchmark de 64 MB:

| Operação | Tempo |
|---|---:|
| Abertura de memória privada | 27,1 ms |
| Abertura de seção comprometida | 9,1 ms |
| Transferência GPU in-place | 10,2–10,3 ms |
| Transferência convencional | 10,3 ms |

A compatibilidade foi comprovada, mas o ganho de FPS durante o gameplay ainda não foi validado.

### Crash confirmado em Shadow::writing

```text
memory allocation of 5948844 bytes failed
Exit code: 0xC0000409

Shadow::writing — shadow.rs:3148
Host::submit — host.rs:5773
Host::send_late — host.rs:5297
Host::execute_parts — host.rs:5291
queue::behind — behind.rs:565
Lane::step — behind.rs:368
```

Resultados confirmados nos arquivos stderr.log, memory.csv e result.json:

- Duração: 136,83 segundos.
- Pico de memória privada: 18,00 GiB.
- Margem mínima de commit: 5,43 MiB.
- 292,2 MB comparados por frame em 467 intervalos.
- 229,2 MB de snapshots por frame.
- 254,5 MB em cópias de pelo menos 1 MiB.

O backtrace identifica a alocação fatal, mas não comprova que Shadow::writing seja responsável por todo o crescimento de memória.

### Prioridades obrigatórias para a próxima IA

1. Corrigir a alocação fatal em Shadow::writing com alocações falíveis, reutilização e recuperação segura de memória.

2. Investigar uma arquitetura de page pool compatível com zero-copy. O driver aceita SEC_COMMIT, mas recusa SEC_RESERVE. Considerar seções comprometidas segmentadas sob demanda, evitando comprometer todo o pool indiscriminadamente.

3. Garantir coerência CPU/GPU sem depender do write-watch para detectar escritas da GPU.

4. Corrigir o tempo de vida dos heaps in-place, sincronização por fences e operações VirtualFree. Nunca liberar páginas enquanto a GPU estiver utilizando seus recursos.

5. Eliminar estruturalmente snapshots e cópias redundantes.

6. Reduzir o overhead de preparação de comandos, inspeção de descriptor heaps e readbacks bloqueantes.

7. Investigar VICTORY_CARD_BUFFERS_MIN_MB e melhorar a política de admissão de buffers na VRAM.

8. Preservar a correção de reutilização das command lists.

9. Investigar DEVICE_RESET e pipelines host ausentes.

### Restrições

- Não modificar configurações do Windows.
- Não aumentar o pagefile.
- Não reduzir resolução ou qualidade gráfica.
- Não utilizar frame generation para mascarar desempenho.
- Não ignorar snapshots necessários à coerência.
- Não declarar melhorias sem benchmarks.
- Priorizar mudanças arquiteturais no código-fonte do VIctory.

### Próximo teste

```powershell
.\scripts\play-max-perf-exp.ps1 -Exe $exe -Profile inplace1
```

O perfil é experimental. O probe comprovou compatibilidade do hardware, mas não garante estabilidade do compartilhamento durante o gameplay.

### Objetivo final

Melhorar significativamente o FPS real, reduzir o consumo de memória e eliminar crashes, desenvolvendo uma arquitetura mais eficiente para o VIctory.

Consultar também docs/memory-audit.md e docs/memory-windows.md.
