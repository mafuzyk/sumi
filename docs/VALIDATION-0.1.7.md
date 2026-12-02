# Sumi 0.1.7 — validação do workspace

## Desktop, sem janela

O ponto de partida foi `d78f7ae`, com a fundação Android já integrada. A captura de referência abriu o documento real `crates/core/tests/fixtures/sumi-0.1.3.sumi` e renderizou `Interface::show`, canvas e egui no mesmo alvo wgpu fora da tela.

| Antes | Depois | Por quê |
| --- | --- | --- |
| Pintar, Borrar e Borracha apareciam no topo e na lateral. Em janelas sem rail, ferramentas extras desapareciam. | Ferramentas de pintura no topo; ferramentas extras no Tool Rail ou no menu **More tools**. | Mantém o acesso mesmo com janela estreita ou com dois docks. |
| O balde cobria a navegação e mantinha o destaque e os sliders do pincel. | Parâmetros abaixo das abas, em uma ou duas linhas. Desfazer/refazer ficam ao alcance; o dock de pincéis, se escolhido, continua disponível. | Trocar de documento e preencher são ações independentes. |
| O Studio Dock reservava até 320 pontos ao seletor de cor. | Divisor redimensionável; aba, tamanho e expansão persistidos; disco compacto com cores recentes. | Dá mais espaço às camadas sem tirar o seletor da mesma região. |
| A barra de status podia sobrepor os controles de zoom em espaço reduzido. | O resumo é truncado antes dos controles; o texto completo aparece ao passar o ponteiro. | Fit e zoom continuam utilizáveis com o dock e em HiDPI. |
| Os valores percentuais dos sliders `Size`/`Opacity` na `SideBar` encostavam nas trilhas, sobretudo em escala `1.5×`. | Aumentado o cabeçalho numérico (`SLIDER_LABEL_HEIGHT = 30`), fonte `10.5` e espaçamento entre rótulo e trilha; estado da barra lateral persistido em `side_bar_shown`. | Leitura numérica limpa em temas escuro (`Slate`) e claro (`Washi`), nos dois lados da tela. |
| Ações do dock `Layers` (`+ Adj`, combo `Blend`, `+ Layer`, `+ Mask`, `Alpha`, `Clip`) tinham raios/ícones mistos e ausência de feedback para ações inválidas. | Cabeçalho com pílula mineral `+ Adj` (`48×28`), bordas unificadas (`7.0`), retorno tátil ao pressionar e esmaecimento + bloqueio quando a camada selecionada não suporta máscara, trava de alfa, clipe ou blend. | Coerência visual entre painel flutuante e dock lateral sem ações silenciosamente quebradas. |

Na referência de 1280×800, a região escura inferior era a margem quadriculada do canvas ajustado à janela, seguida da barra de status de 26 pontos. Não se reproduziu uma faixa preta separada no frame wgpu. A apresentação pelo compositor da janela exige uma verificação distinta.

### Benchmark `--release` (`baseline_bench`, 0.1.7 RC)

Hardware medido: **AMD Radeon(TM) Graphics (Vulkan, AMD proprietary driver `22.20.27.09`)**, `errors=0` em toda a bateria.

| Cenário (`2048×2048` salvo indicação) | Métrica | Resultado |
| --- | --- | --- |
| Composição base (10 camadas) | `full_comp med / p95` | `7.08 ms / 7.56 ms` |
| Traço em cache (10 camadas) | `cached_stroke16 med / p95` | `0.50 ms / 0.60 ms` |
| 3 camadas de ajuste + máscara | `cold / cached med (p95)` | `12.59 ms / 0.16 ms (0.23 ms)` |
| Filtro WGSL: `BrightnessContrast` | mediana (5 execuções) | `6.67 ms` |
| Filtro WGSL: `Levels` | mediana (5 execuções) | `6.82 ms` |
| Filtro WGSL: `Grayscale` | mediana (5 execuções) | `6.75 ms` |
| Filtro WGSL: `DropShadow` | mediana (5 execuções) | `10.22 ms` |
| Filtro WGSL: `Mosaic` | mediana (5 execuções) | `7.33 ms` |
| Filtro WGSL: `FocusLines` | mediana (5 execuções) | `7.64 ms` |
| Sessão estendida (50 traços + 10× undo/redo) | `stroke med (p95) / undo / redo / trim` | `0.78 ms (3.40 ms) / 0.20 ms / 0.15 ms / 0.01 ms` |
| Salvamento / Abertura `.sumi` / Export `.png` | `save / open / export_sumi / export_png` | `52.2 ms / 1.5 ms / 43.4 ms / 24.9 ms` |

### Reprodução

```sh
cargo test --locked -j 1 -p sumi-desktop workspace_compact_tools -- --test-threads=1
SUMI_WORKSPACE_CAPTURES=/tmp/sumi-workspace cargo test --locked -j 1 \
  -p sumi-desktop workspace_headless_capture -- --ignored --test-threads=1
cargo run --release --locked -p sumi-core --example baseline_bench
```

O primeiro teste clica no menu compacto, entra no balde, troca para outra aba enquanto o balde está ativo e sai pelo botão **Done**. O segundo renderiza pincel e balde a 1280×800 (Inkstone), 900×700 pontos a 1,5× (Washi, controles no lado oposto) e 640×480 pontos a 1,5× (compacto). A captura verifica as dimensões do contexto do balde, evita sobreposição com as abas e falha se a GPU não renderizar.

## Gates que exigem outra validação

- A captura não passa pelo compositor do sistema ou pela fila de eventos nativos. Ficam em aberto a avaliação com artistas, caneta física, acessibilidade assistiva e a medição de latência de entrada.
- O [ADR Android](ADR-0.1.7-android.md) descreve o que o runtime aceita. A Activity, a superfície nativa e a validação num Android ARM64 físico ainda são necessárias (`adb` e dispositivo físico ausentes neste ambiente).
- A [matriz de compatibilidade](COMPATIBILITY-0.1.7.md) consolida alvos, formatos e gates abertos (incluindo instalador Windows `.msi` via WiX Toolset e atualização de `PKGBUILD`/`.SRCINFO` do AUR após autorização explícita de release pública).
